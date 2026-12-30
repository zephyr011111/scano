use scano_core::{
    config::*,
    cosmic_text::{FontSystem, SwashCache},
    layout::*,
    model::*,
};
use image::{
    ColorType, ImageEncoder, RgbImage, RgbaImage,
    codecs::jpeg::JpegEncoder,
    imageops,
};
use scano_ocr::{OcrEngine, OcrRouter, YoudaoFreeOcrClient};
use scano_platform::secrets::SystemSecretStore;
use scano_translate::*;
use std::{io::Cursor, sync::{Arc, Mutex, OnceLock}, time::Instant};

const MAX_OCR_EDGE: u32 = 1280;

type Error = Box<dyn std::error::Error + Send + Sync>;
const TARGET: &str = "zh-CHS";
// T1, section on image translation. The OCR client supplies clientele=deskdict.
const IMAGE_TRANSLATE_SECRET: &str = "VPaHE3kX_vl4BhgYiu2n";

#[derive(Debug,Clone)]
pub struct Document {
    pub session: TranslationOverlaySession,
    integrated: Vec<Option<String>>,
    pub actual_source: String,
    pub target_lang: String,
    pub ocr_offline: bool,
}
impl Document {
    pub fn new(session: TranslationOverlaySession,
        integrated: Vec<Option<String>>) -> Self {
        Self {
            session,
            integrated,
            actual_source: String::new(),
            target_lang: TARGET.to_string(),
            ocr_offline: false,
        }
    }
}
#[derive(Clone,Debug)]
pub enum Output { Text(String), Image(Box<Document>), }

#[derive(Clone, Debug)]
pub enum StreamEvent {
    Partial(Box<Document>),
    Done(Result<Output, String>),
}

pub(crate) fn prefer_local_ocr(cfg: &AppConfig) -> bool {
    cfg.default_ocr_id == "local-oar"
        || cfg
            .ocr_profiles
            .iter()
            .any(|p| p.id == cfg.default_ocr_id && p.provider == OcrProviderKind::LocalOar)
}

/// Fires background pre-warming of the local OCR engine when the user starts
/// dragging a screenshot selection rectangle, hiding cold-start latency (~500ms)
/// behind selection time without waking the discrete GPU during idle UI usage.
pub fn prewarm_local_ocr_async(cfg: Arc<AppConfig>) {
    if !prefer_local_ocr(&cfg) {
        return;
    }
    tokio::spawn(async {
        local_ocr_worker().prewarm().await;
    });
}

fn is_trusted_doclayout_region(region: &scano_ocr::OcrRegionResult) -> bool {
    let kind = region.layout_kind.as_deref().unwrap_or("");
    let score = region.layout_score.unwrap_or(0.0);
    let is_leaf = matches!(
        kind,
        "text"
            | "abstract"
            | "doc_title"
            | "paragraph_title"
            | "figure_title"
            | "table_title"
            | "chart_title"
            | "header"
            | "footer"
            | "footnote"
            | "aside_text"
            | "reference"
    );
    is_leaf
        && score >= 0.55
        && scano_core::layout::is_region_structurally_coherent(&region.lines)
}

fn translation_cache() -> &'static Mutex<std::collections::HashMap<(String, String, String), String>> {
    static CACHE: OnceLock<Mutex<std::collections::HashMap<(String, String, String), String>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(std::collections::HashMap::new()))
}

fn cache_get(provider: &str, target: &str, text: &str) -> Option<String> {
    translation_cache()
        .lock()
        .ok()?
        .get(&(provider.to_string(), target.to_string(), text.to_string()))
        .cloned()
}

fn cache_put(provider: &str, target: &str, text: &str, translated: &str) {
    if let Ok(mut map) = translation_cache().lock() {
        if map.len() >= 512 {
            map.clear();
        }
        map.insert((provider.to_string(), target.to_string(), text.to_string()), translated.to_string());
    }
}

pub async fn warmup_network() {
    if let Ok(bing) = cached_bing_raw() {
        bing.warmup().await;
    }
}

fn rgba_to_rgb(img: &RgbaImage) -> RgbImage {
    let raw = img.as_raw();
    let mut rgb = Vec::with_capacity((raw.len() / 4) * 3);
    for px in raw.chunks_exact(4) {
        rgb.extend_from_slice(&px[..3]);
    }
    RgbImage::from_raw(img.width(), img.height(), rgb).expect("rgb buffer size matches")
}

fn encode_ocr_jpeg(img: &RgbaImage) -> Result<(Vec<u8>, f32, f32), image::ImageError> {
    let (w, h) = img.dimensions();
    let max_edge = w.max(h);
    let (rgb, sx, sy) = if max_edge > MAX_OCR_EDGE {
        let scale = max_edge as f32 / MAX_OCR_EDGE as f32;
        let nw = ((w as f32 / scale).round() as u32).max(1);
        let nh = ((h as f32 / scale).round() as u32).max(1);
        let resized = imageops::resize(img, nw, nh, imageops::FilterType::Triangle);
        (rgba_to_rgb(&resized), w as f32 / nw as f32, h as f32 / nh as f32)
    } else {
        (rgba_to_rgb(img), 1.0, 1.0)
    };
    let mut buf = Cursor::new(Vec::new());
    JpegEncoder::new_with_quality(&mut buf, 78).write_image(
        rgb.as_raw(),
        rgb.width(),
        rgb.height(),
        ColorType::Rgb8.into(),
    )?;
    Ok((buf.into_inner(), sx, sy))
}

fn rescale_bbox(b: &mut RectF, sx: f32, sy: f32) {
    b.x *= sx;
    b.y *= sy;
    b.w *= sx;
    b.h *= sy;
}

fn rescale_ocr_output(out: &mut scano_ocr::OcrOutput, sx: f32, sy: f32) {
    if (sx - 1.0).abs() < f32::EPSILON && (sy - 1.0).abs() < f32::EPSILON {
        return;
    }
    for l in &mut out.lines {
        rescale_bbox(&mut l.bbox, sx, sy);
    }
    for r in &mut out.regions {
        rescale_bbox(&mut r.bbox, sx, sy);
        if let Some(lh) = &mut r.line_height {
            *lh *= sy;
        }
        for l in &mut r.lines {
            rescale_bbox(&mut l.bbox, sx, sy);
        }
    }
}

fn build_document_from_ocr(
    out: scano_ocr::OcrOutput,
    original: Arc<RgbaImage>,
    w: u32,
    h: u32,
    ocr_offline: bool,
) -> Document {
    let has_region_lines = out
        .regions
        .iter()
        .any(|r| r.lines.iter().any(|l| !l.text.trim().is_empty()));
    let (paragraphs, integrated) = if has_region_lines {
        let mut paragraphs = Vec::new();
        let mut integrated = Vec::new();
        for region in &out.regions {
            let region_tr = region
                .translated_text
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .map(str::to_owned);
            let trusted_local = out.provider_id == "local-oar" && is_trusted_doclayout_region(region);
            if region_tr.is_some() || trusted_local {
                if let Some(mut p) = scano_core::layout::paragraph_from_region_with_line_height(
                    region.lines.clone(),
                    region.line_height,
                    &original,
                ) {
                    // Whole-paragraph heading bold via DocLayout: accept title boxes with
                    // moderate-to-high confidence (>= 0.55), 1-2 short lines (<= 80 chars),
                    // and no sentence-ending punctuation.
                    let is_confident_title = matches!(
                        region.layout_kind.as_deref(),
                        Some("doc_title" | "paragraph_title")
                    ) && region.layout_score.unwrap_or(0.0) >= 0.55;
                    let trimmed_src = p.source_text.trim();
                    let ends_punct = trimmed_src
                        .chars()
                        .last()
                        .is_some_and(|c| matches!(c, '.' | '。' | '!' | '！' | '?' | '？'));
                    if is_confident_title
                        && p.source_lines.len() <= 2
                        && trimmed_src.chars().count() <= 80
                        && !ends_punct
                    {
                        p.style.is_heading = true;
                    }
                    p.id = paragraphs.len() as u32;
                    paragraphs.push(p);
                    integrated.push(region_tr);
                }
                continue;
            }
            let mut sub = cluster_lines_to_paragraphs(region.lines.clone(), &original);
            for mut p in sub.drain(..) {
                p.id = paragraphs.len() as u32;
                paragraphs.push(p);
                integrated.push(None);
            }
        }
        (paragraphs, integrated)
    } else {
        let paragraphs = cluster_lines_to_paragraphs(out.lines, &original);
        let integrated = paragraphs
            .iter()
            .map(|p| region_translation(&p.source_lines, &out.regions))
            .collect();
        (paragraphs, integrated)
    };
    let mut paragraphs = paragraphs;
    // Secondary heading heuristic (works for both local & cloud OCR): when a page
    // has multiple paragraphs, a standalone short 1..=2 line block whose font size is
    // clearly larger (>= 1.18x) than the page's median body font size is a heading.
    if paragraphs.len() >= 2 {
        let mut body_sizes: Vec<f32> = paragraphs
            .iter()
            .filter(|p| p.source_lines.len() >= 2 || p.source_text.chars().count() > 40)
            .map(|p| p.style.orig_font_size)
            .collect();
        if body_sizes.is_empty() {
            body_sizes = paragraphs.iter().map(|p| p.style.orig_font_size).collect();
        }
        body_sizes.sort_by(f32::total_cmp);
        let median_body = body_sizes[body_sizes.len() / 2];
        if median_body > 0.0 {
            for p in &mut paragraphs {
                if p.style.is_heading || p.style.bold_prefix || p.style.is_vertical || p.source_lines.len() > 2 {
                    continue;
                }
                let trimmed = p.source_text.trim();
                let chars = trimmed.chars().count();
                let ends_punct = trimmed
                    .chars()
                    .last()
                    .is_some_and(|c| matches!(c, '.' | '。' | '?' | '？'));
                if (2..=72).contains(&chars)
                    && !ends_punct
                    && p.style.orig_font_size >= median_body * 1.18
                {
                    p.style.is_heading = true;
                }
            }
        }
    }
    // Keep original pixels untouched until translations actually arrive (avoids erasing
    // failed/empty paragraphs or leaving blank holes on partial streaming frames).
    let base = original.clone();
    let mut doc = Document::new(
        TranslationOverlaySession {
            image_width: w,
            image_height: h,
            dpi_scale: 1.,
            original_image: original,
            inpainted_image: base.clone(),
            rendered_image: base,
            view_mode: OverlayViewMode::Translated,
            paragraphs,
            selection: None,
        },
        integrated,
    );
    doc.ocr_offline = ocr_offline;
    doc
}

/// Streaming screenshot pipeline: for long multi-paragraph local-OCR screenshots,
/// emits a `Partial` document with the top 1–2 paragraphs translated and rendered
/// as soon as priority recognition finishes, then emits `Done` with the full
/// document (reusing cached translations for the already-translated paragraphs).
pub fn process_stream(
    screen: Arc<RgbaImage>,
    region: [u32; 4],
    ocr_only: bool,
    cfg: Arc<AppConfig>,
    index: usize,
    allow_race: bool,
) -> tokio::sync::mpsc::UnboundedReceiver<StreamEvent> {
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    tokio::spawn(async move {
        if ocr_only || !prefer_local_ocr(&cfg) {
            let res = process_with_race(screen, region, ocr_only, cfg, index, allow_race)
                .await
                .map_err(|e| e.to_string());
            let _ = tx.send(StreamEvent::Done(res));
            return;
        }
        let [x, y, w, h] = region;
        let t0 = Instant::now();
        let original = match tokio::task::spawn_blocking(move || {
            Arc::new(imageops::crop_imm(&*screen, x, y, w, h).to_image())
        })
        .await
        {
            Ok(img) => img,
            Err(e) => {
                let _ = tx.send(StreamEvent::Done(Err(e.to_string())));
                return;
            }
        };

        let ocr_start = Instant::now();
        let src_for_rgb = original.clone();
        let rgb = match tokio::task::spawn_blocking(move || rgba_to_rgb(&src_for_rgb)).await {
            Ok(r) => r,
            Err(e) => {
                let _ = tx.send(StreamEvent::Done(Err(e.to_string())));
                return;
            }
        };

        let final_sent = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (ptx, mut prx) = tokio::sync::mpsc::unbounded_channel::<scano_ocr::OcrOutput>();
        let partial_task = {
            let tx = tx.clone();
            let original = original.clone();
            let cfg = cfg.clone();
            let final_sent = final_sent.clone();
            tokio::spawn(async move {
                if let Some(mut partial_out) = prx.recv().await {
                    partial_out.lines.retain(|l| !l.text.trim().is_empty());
                    if partial_out.lines.is_empty()
                        || final_sent.load(std::sync::atomic::Ordering::Acquire)
                    {
                        return;
                    }
                    let doc = match tokio::task::spawn_blocking(move || {
                        build_document_from_ocr(partial_out, original, w, h, true)
                    })
                    .await
                    {
                        Ok(d) if !d.session.paragraphs.is_empty() => d,
                        _ => return,
                    };
                    if let Ok((Output::Image(rendered), _, _, _)) =
                        translate_timed(doc, cfg, index, TARGET, allow_race).await
                    {
                        if !final_sent.load(std::sync::atomic::Ordering::Acquire) {
                            eprintln!(
                                "[scano] stream first-batch ready in {}ms ({} paragraphs)",
                                t0.elapsed().as_millis(),
                                rendered.session.paragraphs.len()
                            );
                            let _ = tx.send(StreamEvent::Partial(rendered));
                        }
                    }
                }
            })
        };

        let local_res = recognize_local_rgb_streaming(rgb, move |partial| {
            let _ = ptx.send(partial);
        })
        .await;

        let mut out = match local_res {
            Ok(out) => out,
            Err(e) => {
                eprintln!("OCR local-oar: {e}");
                final_sent.store(true, std::sync::atomic::Ordering::Release);
                partial_task.abort();
                // Fall back directly to cloud OCR (skip retrying the just-failed local OCR).
                let res = process_with_race_inner(
                    original,
                    [0, 0, w, h],
                    ocr_only,
                    cfg,
                    index,
                    TARGET,
                    allow_race,
                    true,
                )
                .await
                .map_err(|e| e.to_string());
                let _ = tx.send(StreamEvent::Done(res));
                return;
            }
        };
        let ocr_ms = ocr_start.elapsed().as_millis();
        out.lines.retain(|l| !l.text.trim().is_empty());
        if out.lines.is_empty() {
            final_sent.store(true, std::sync::atomic::Ordering::Release);
            let _ = tx.send(StreamEvent::Done(Err("未识别到文字".into())));
            return;
        }
        // Let the first-batch translation finish populating the cache if it's almost done
        // (up to 40ms wait is negligible, otherwise proceed immediately).
        let inpaint_start = Instant::now();
        let doc = match tokio::task::spawn_blocking(move || {
            build_document_from_ocr(out, original, w, h, true)
        })
        .await
        {
            Ok(d) => d,
            Err(e) => {
                final_sent.store(true, std::sync::atomic::Ordering::Release);
                let _ = tx.send(StreamEvent::Done(Err(e.to_string())));
                return;
            }
        };
        let inpaint_ms = inpaint_start.elapsed().as_millis();
        if doc.session.paragraphs.is_empty() {
            final_sent.store(true, std::sync::atomic::Ordering::Release);
            let _ = tx.send(StreamEvent::Done(Err("未找到有效文字区域".into())));
            return;
        }
        let res = translate_timed(doc, cfg, index, TARGET, allow_race).await;
        final_sent.store(true, std::sync::atomic::Ordering::Release);
        match res {
            Ok((output, tr_id, translate_ms, raster_ms)) => {
                let render_ms = inpaint_ms + raster_ms;
                eprintln!(
                    "[scano] ocr(local-oar)={ocr_ms}ms translate({tr_id})={translate_ms}ms render={render_ms}ms total={}ms",
                    t0.elapsed().as_millis()
                );
                let _ = tx.send(StreamEvent::Done(Ok(output)));
            }
            Err(e) => {
                let _ = tx.send(StreamEvent::Done(Err(e.to_string())));
            }
        }
    });
    rx
}

pub async fn process_with_race(screen: Arc<RgbaImage>, region: [u32; 4],
    ocr_only: bool, cfg: Arc<AppConfig>, index: usize, allow_race: bool)
    -> Result<Output, Error> {
    process_with_race_to(screen, region, ocr_only, cfg, index, TARGET, allow_race).await
}

pub async fn process_with_race_to(screen: Arc<RgbaImage>, region: [u32; 4],
    ocr_only: bool, cfg: Arc<AppConfig>, index: usize, target: &str, allow_race: bool)
    -> Result<Output, Error> {
    process_with_race_inner(screen, region, ocr_only, cfg, index, target, allow_race, false).await
}

async fn process_with_race_inner(screen: Arc<RgbaImage>, [x, y, w, h]: [u32; 4],
    ocr_only: bool, cfg: Arc<AppConfig>, index: usize, target: &str, allow_race: bool, skip_local: bool)
    -> Result<Output, Error> {
    let t0 = Instant::now();
    let original = tokio::task::spawn_blocking(move || {
        Arc::new(imageops::crop_imm(&*screen, x, y, w, h).to_image())
    })
    .await?;

    let ocr_start = Instant::now();
    // Only prefer local OCR when explicitly selected as default; otherwise use fast online
    // integrated OCR first and silently fall back to local OCR when offline/failing.
    let prefer_local = !skip_local && prefer_local_ocr(&cfg);

    let mut local_out = None;
    if prefer_local {
        let src = original.clone();
        let rgb = tokio::task::spawn_blocking(move || rgba_to_rgb(&src)).await?;
        match recognize_local_rgb(rgb).await {
            Ok(out) => local_out = Some(out),
            Err(e) => eprintln!("OCR local-oar: {e}"),
        }
    }

    let mut out = if let Some(out) = local_out {
        out
    } else {
        let src = original.clone();
        let (jpeg, sx, sy) = tokio::task::spawn_blocking(move || encode_ocr_jpeg(&src)).await??;
        let mut router = OcrRouter::default();
        let mut profiles = cfg.ocr_profiles.clone();
        profiles.sort_by_key(|p| p.id != cfg.default_ocr_id);
        for p in profiles {
            if p.provider == OcrProviderKind::LocalOar {
                continue;
            }
            let profile = p.clone();
            match tokio::task::spawn_blocking(move || ocr_engine(&profile)).await? {
                Ok(client) => router.register(p, client),
                Err(e) => eprintln!("OCR {}: {e}", p.id),
            }
        }
        match router.recognize(&jpeg, "auto", TARGET).await {
            Ok(mut out) => {
                rescale_ocr_output(&mut out, sx, sy);
                out
            }
            Err(cloud_err) if !prefer_local => {
                // Fall back to lossless RGB local OCR directly (never feed compressed JPEG).
                let ready = tokio::task::spawn_blocking(|| {
                    scano_ocr::inspect_local_ocr(&scano_ocr::default_ocr_models_dir()).ready
                })
                .await?;
                if ready {
                    let src_fb = original.clone();
                    let rgb = tokio::task::spawn_blocking(move || rgba_to_rgb(&src_fb)).await?;
                    recognize_local_rgb(rgb).await.map_err(|_| cloud_err)?
                } else {
                    return Err(cloud_err.into());
                }
            }
            Err(e) => return Err(e.into()),
        }
    };
    let ocr_ms = ocr_start.elapsed().as_millis();
    let ocr_id = out.provider_id.clone();
    let ocr_offline = out.provider_id == "local-oar"
        || cfg.ocr_profiles.iter().any(|p| p.id == out.provider_id && p.provider == OcrProviderKind::LocalOar);
    out.lines.retain(|l| !l.text.trim().is_empty());
    if out.lines.is_empty() { return Err("未识别到文字".into()) }
    if ocr_only {
        // Group lines with >50% vertical overlap as the same row and sort left-to-right.
        out.lines.sort_by(|a, b| {
            let overlap_y = (a.bbox.bottom().min(b.bbox.bottom()) - a.bbox.y.max(b.bbox.y)).max(0.0);
            let min_h = a.bbox.h.min(b.bbox.h).max(1.0);
            if overlap_y / min_h > 0.5 {
                a.bbox.x.total_cmp(&b.bbox.x)
            } else {
                a.bbox.y.total_cmp(&b.bbox.y).then(a.bbox.x.total_cmp(&b.bbox.x))
            }
        });
        eprintln!("[scano] ocr({ocr_id})={ocr_ms}ms total={}ms", t0.elapsed().as_millis());
        return Ok(Output::Text(out.lines.into_iter().map(|l|
                                    l.text).collect::<Vec<_>>().join("\n")))
    }
    let inpaint_start = Instant::now();
    let doc = tokio::task::spawn_blocking(move || {
        build_document_from_ocr(out, original, w, h, ocr_offline)
    }).await?;
    let inpaint_ms = inpaint_start.elapsed().as_millis();
    if doc.session.paragraphs.is_empty() {
        return Err("未找到有效文字区域".into())
    }
    let (output, tr_id, translate_ms, raster_ms) = translate_timed(doc, cfg, index, target, allow_race).await?;
    let render_ms = inpaint_ms + raster_ms;
    eprintln!(
        "[scano] ocr({ocr_id})={ocr_ms}ms translate({tr_id})={translate_ms}ms render={render_ms}ms total={}ms",
        t0.elapsed().as_millis()
    );
    Ok(output)
}

// Only reuse complete regions. A split region must not duplicate the
// same translation across multiple local paragraphs.
fn region_translation(mut lines: &[OcrLine], regions: &[scano_ocr::OcrRegionResult]) -> Option<String> {
    let mut parts = Vec::new();
    while !lines.is_empty() {
        let region = regions.iter().find(|r| {
            !r.lines.is_empty() && r.lines.len() <= lines.len()
                && r.lines.iter().zip(lines).all(|(a,b)| a.text == b.text && a.bbox == b.bbox)
        })?;
        parts.push(region.translated_text.as_deref().filter(|s| !s.trim().is_empty())?);
        lines = &lines[region.lines.len()..];
    }
    Some(parts.join("\n"))
}

fn local_ocr_worker() -> Arc<scano_ocr::WorkerOcrClient> {
    static WORKER: OnceLock<Arc<scano_ocr::WorkerOcrClient>> = OnceLock::new();
    WORKER
        .get_or_init(|| Arc::new(scano_ocr::WorkerOcrClient::new(scano_ocr::default_ocr_models_dir())))
        .clone()
}

async fn recognize_local_rgb(rgb: RgbImage) -> Result<scano_ocr::OcrOutput, scano_ocr::OcrError> {
    local_ocr_worker().recognize_rgb(rgb).await
}

async fn recognize_local_rgb_streaming<F>(
    rgb: RgbImage,
    on_partial: F,
) -> Result<scano_ocr::OcrOutput, scano_ocr::OcrError>
where
    F: FnMut(scano_ocr::OcrOutput) + Send + 'static,
{
    local_ocr_worker().recognize_rgb_streaming(rgb, on_partial).await
}

fn local_ocr_engine() -> Arc<scano_ocr::LocalOarOcrEngine> {
    static ENGINE: OnceLock<Arc<scano_ocr::LocalOarOcrEngine>> = OnceLock::new();
    ENGINE
        .get_or_init(|| Arc::new(scano_ocr::LocalOarOcrEngine::new(scano_ocr::default_ocr_models_dir())))
        .clone()
}

pub fn unload_local_ocr() {
    local_ocr_worker().unload();
    local_ocr_engine().unload();
}

#[derive(Default)]
struct HttpClientCache {
    youdao_ocr: Option<Arc<YoudaoFreeOcrClient>>,
    google: Option<Arc<GoogleFreeTranslator>>,
    bing: Option<Arc<BingFreeTranslator>>,
    volc: Option<Arc<dyn Translator>>,
}

fn http_cache() -> &'static Mutex<HttpClientCache> {
    static CACHE: OnceLock<Mutex<HttpClientCache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HttpClientCache::default()))
}

pub fn reset_http_clients() {
    if let Ok(mut g) = http_cache().lock() {
        *g = HttpClientCache::default();
    }
}

fn get_or_init_client<T: Clone>(
    project: impl Fn(&mut HttpClientCache) -> &mut Option<T>,
    build: impl FnOnce() -> Result<T, Error>,
) -> Result<T, Error> {
    if let Ok(mut g) = http_cache().lock()
        && let Some(existing) = project(&mut g)
    {
        return Ok(existing.clone());
    }
    let created = build()?;
    if let Ok(mut g) = http_cache().lock() {
        *project(&mut g) = Some(created.clone());
    }
    Ok(created)
}

fn cached_youdao_ocr() -> Result<Arc<dyn OcrEngine>, Error> {
    Ok(get_or_init_client(
        |c| &mut c.youdao_ocr,
        || Ok(Arc::new(YoudaoFreeOcrClient::new(IMAGE_TRANSLATE_SECRET.into())?)),
    )?)
}

fn cached_google() -> Result<Arc<dyn Translator>, Error> {
    Ok(get_or_init_client(
        |c| &mut c.google,
        || Ok(Arc::new(GoogleFreeTranslator::new()?)),
    )?)
}

pub(crate) fn cached_bing_raw() -> Result<Arc<BingFreeTranslator>, Error> {
    get_or_init_client(
        |c| &mut c.bing,
        || Ok(Arc::new(BingFreeTranslator::new()?)),
    )
}

fn cached_bing() -> Result<Arc<dyn Translator>, Error> {
    Ok(cached_bing_raw()?)
}

fn cached_volc(p: &TranslateProfile) -> Result<Arc<dyn Translator>, Error> {
    get_or_init_client(
        |c| &mut c.volc,
        || scano_translate::build_translator(p, None).ok_or_else(|| "火山翻译初始化失败".into()),
    )
}

pub fn warmup() {
    let _ = cached_youdao_ocr();
    let _ = cached_bing();
    let _ = cached_google();
    let _ = cached_volc(&TranslateProfile::new("volcengine", TranslateProviderKind::VolcengineFree));
}

struct FontSlot {
    inner: Option<(FontSystem, SwashCache)>,
    generation: u64,
}

fn font_slot() -> &'static Mutex<FontSlot> {
    static FONTS: OnceLock<Mutex<FontSlot>> = OnceLock::new();
    FONTS.get_or_init(|| Mutex::new(FontSlot { inner: None, generation: 0 }))
}

fn with_fonts<R>(f: impl FnOnce(&mut FontSystem, &mut SwashCache) -> R) -> (R, u64) {
    let slot = font_slot();
    let mut guard = slot.lock().unwrap_or_else(|e| e.into_inner());
    let (fonts, cache) = guard
        .inner
        .get_or_insert_with(|| (FontSystem::new(), SwashCache::new()));
    let out = f(fonts, cache);
    guard.generation = guard.generation.wrapping_add(1);
    (out, guard.generation)
}

fn schedule_font_unload(generation: u64) {
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(60)).await;
        let mut guard = font_slot().lock().unwrap_or_else(|e| e.into_inner());
        if guard.generation == generation {
            guard.inner = None;
        }
    });
}

fn ocr_engine(p: &OcrProfile) -> Result<Arc<dyn OcrEngine>, Error> {
    use OcrProviderKind::*;
    if p.provider == YoudaoFree {
        return cached_youdao_ocr();
    }
    if p.provider == LocalOar {
        return Ok(local_ocr_engine())
    }
    let secret = SystemSecretStore.get(&format!("ocr/{}",p.id))?.unwrap_or_default();
    let (id,key) = secret.split_once(':').ok_or("需要 ID:Secret")?;
    let (id,key) = (id.trim().to_owned(),key.trim().to_owned());
    Ok(match p.provider {
        YoudaoCloud => Arc::new(scano_ocr::YoudaoCloudOcrClient::new(id,key)?.with_image_translation(true)),
        Baidu => Arc::new(scano_ocr::BaiduOcrClient::new(id,key)?),
        Tencent => Arc::new(scano_ocr::TencentOcrClient::new(id,key)?),
        YoudaoFree | LocalOar => unreachable!(),
    })
}

pub fn secret(p: &TranslateProfile) -> std::io::Result<Option<String>> {
    use TranslateProviderKind::*;
    match p.provider {
        GoogleFree
        | BingFree
        | YoudaoFree
        | VolcengineFree
        | YoudaoWebFree
        | BilibiliFree
        | MicrosoftFree
        | TransmartFree
        | IcibaFree
        | YandexFree
        | LocalLlama
        | LocalNmt => Ok(None),
        _ => SystemSecretStore.get(&format!("translate/{}", p.id)),
    }
}

pub(crate) fn engine(p: &TranslateProfile) -> Result<Arc<dyn Translator>, Error> {
    match p.provider {
        TranslateProviderKind::GoogleFree => return cached_google(),
        TranslateProviderKind::BingFree => return cached_bing(),
        TranslateProviderKind::VolcengineFree => return cached_volc(p),
        _ => {}
    }
    let secret = secret(p)?;
    let (profile, prompt) = crate::settings::split_prompt(p);
    if profile.provider == TranslateProviderKind::OpenAiCompat && !prompt.is_empty() {
        return Ok(Arc::new(OpenAiCompatTranslator::new(
            profile.endpoint.as_deref().ok_or("缺少地址")?,
            secret.unwrap_or_default(),
            profile.model.ok_or("缺少模型")?,
            prompt,
        )?));
    }
    scano_translate::build_translator(&profile, secret.as_deref())
        .ok_or_else(|| "翻译源不可用，请检查类型、地址、模型和凭据".into())
}

fn is_cjk(c: char) -> bool {
    matches!(
        c as u32,
        0x4E00..=0x9FFF | 0x3400..=0x4DBF | 0xF900..=0xFAFF | 0x3040..=0x30FF | 0x31F0..=0x31FF
    )
}

fn normalize_bracket_pair(chars: &mut [char], half_open: char, half_close: char, full_open: char, full_close: char) {
    let len = chars.len();
    let mut i = 0;
    while i < len {
        if chars[i] == half_open || chars[i] == full_open {
            if let Some(rel_end) = chars[i + 1..]
                .iter()
                .position(|&c| c == half_close || c == full_close || c == half_open || c == full_open)
            {
                let end = i + 1 + rel_end;
                if chars[end] == half_close || chars[end] == full_close {
                    let has_cjk = chars[i + 1..end].iter().any(|&c| is_cjk(c));
                    if has_cjk || chars[i] == full_open || chars[end] == full_close {
                        chars[i] = full_open;
                        chars[end] = full_close;
                    }
                    i = end + 1;
                    continue;
                }
            }
        }
        i += 1;
    }
}

/// Normalizes mixed/half-width brackets and punctuation in Chinese translations
/// (e.g. `[智能定时]` / `[智能定时】` -> `【智能定时】`, `(中文）` -> `（中文）`,
/// `中文,中文?` -> `中文，中文？`) while leaving pure ASCII/code/URL/numeric tokens untouched.
pub(crate) fn normalize_cjk_punctuation(input: &str) -> String {
    if !input.chars().any(is_cjk) {
        return input.to_string();
    }
    let mut chars: Vec<char> = input.chars().collect();
    normalize_bracket_pair(&mut chars, '[', ']', '【', '】');
    normalize_bracket_pair(&mut chars, '(', ')', '（', '）');

    let len = chars.len();
    for idx in 0..len {
        let prev_is_cjk = idx > 0
            && (is_cjk(chars[idx - 1])
                || matches!(chars[idx - 1], '】' | '）' | '”' | '》' | '」'));
        if !prev_is_cjk {
            continue;
        }
        let next_is_digit = idx + 1 < len && chars[idx + 1].is_ascii_digit();
        chars[idx] = match chars[idx] {
            ',' if !next_is_digit => '，',
            ';' => '；',
            '?' => '？',
            '!' => '！',
            other => other,
        };
    }

    chars.into_iter().collect()
}

pub async fn translate_to(doc: Document, cfg: Arc<AppConfig>, index: usize, target: &str)
    -> Result<Output, Error> {
    let (output, _, _, _) = translate_timed(doc, cfg, index, target, false).await?;
    Ok(output)
}

fn is_race_free_provider(kind: TranslateProviderKind) -> bool {
    matches!(
        kind,
        TranslateProviderKind::VolcengineFree
            | TranslateProviderKind::BingFree
            | TranslateProviderKind::GoogleFree
    )
}

/// Select enabled free providers eligible for concurrent racing.
/// Strictly respects `cfg.translate_profiles` — never synthesizes disabled or unconfigured providers.
fn select_race_profiles(cfg: &AppConfig, selected: &TranslateProfile) -> Vec<TranslateProfile> {
    let eligible = is_race_free_provider(selected.provider)
        || selected.provider == TranslateProviderKind::YoudaoFree;
    if !eligible {
        return Vec::new();
    }
    let mut out = Vec::new();
    if is_race_free_provider(selected.provider)
        && cfg.translate_profiles.iter().any(|p| p.id == selected.id)
    {
        out.push(selected.clone());
    }
    for p in &cfg.translate_profiles {
        if is_race_free_provider(p.provider) && !out.iter().any(|e| e.id == p.id) {
            out.push(p.clone());
        }
    }
    out
}

async fn translate_timed(mut doc: Document, cfg: Arc<AppConfig>, index: usize, target: &str, allow_race: bool)
    -> Result<(Output, String, u128, u128), Error> {
    let target = if target.trim().is_empty() { TARGET } else { target.trim() };
    doc.target_lang = target.to_string();
    let initial_selected =
        cfg.translate_profiles.get(index).ok_or("没有翻译源")?;
    // YoudaoFree only supplies integrated Chinese OCR translations; when the user
    // selects another target language, transparently route to the first enabled text engine.
    let selected = if initial_selected.provider == TranslateProviderKind::YoudaoFree && target != TARGET {
        cfg.translate_profiles
            .iter()
            .find(|p| p.provider != TranslateProviderKind::YoudaoFree)
            .ok_or("有道截图一体化仅支持译成中文，请先启用其他翻译源")?
    } else {
        initial_selected
    };
    doc.actual_source = selected.id.clone();
    let s = &mut doc.session;
    let mut pending = Vec::new();
    for (i, p) in s.paragraphs.iter_mut().enumerate() {
        if selected.provider == TranslateProviderKind::YoudaoFree
            && target == TARGET
            && let Some(text) = &doc.integrated[i]
        {
            p.translated_text = text.clone()
        } else if let Some(cached) = cache_get(&selected.id, target, &p.source_text) {
            p.translated_text = cached;
        } else {
            pending.push(i)
        }
    }
    let tr_start = Instant::now();
    if !pending.is_empty() {
        let req = TranslateRequest {
            texts: pending.iter().map(|&i| s.paragraphs[i].source_text.clone()).collect(),
            from: "auto".into(),
            to: target.into(),
        };
        let race_profiles = if allow_race {
            select_race_profiles(&cfg, selected)
        } else {
            Vec::new()
        };
        let result = if race_profiles.len() > 1 {
            let mut race_router = TranslateRouter::default();
            for p in &race_profiles {
                let profile = p.clone();
                match tokio::task::spawn_blocking(move || engine(&profile)).await? {
                    Ok(c) => race_router.register(p.clone(), c),
                    Err(e) => eprintln!("{e}"),
                }
            }
            match race_router.translate_race(&req).await {
                Ok(res) => res,
                Err(race_err) => {
                    let mut fallback = TranslateRouter::default();
                    for p in cfg.translate_profiles.iter().filter(|p| {
                        p.provider != TranslateProviderKind::YoudaoFree
                            && !race_profiles.iter().any(|r| r.id == p.id)
                    }) {
                        let profile = p.clone();
                        match tokio::task::spawn_blocking(move || engine(&profile)).await? {
                            Ok(c) => fallback.register(p.clone(), c),
                            Err(e) => eprintln!("{e}"),
                        }
                    }
                    fallback.translate_with_fallback(&req).await.map_err(|_| race_err)?
                }
            }
        } else {
            let mut router = TranslateRouter::default();
            if allow_race {
                for p in std::iter::once(selected)
                    .chain(cfg.translate_profiles.iter().filter(|p| p.id != selected.id))
                {
                    if p.provider == TranslateProviderKind::YoudaoFree {
                        continue;
                    }
                    let profile = p.clone();
                    let client = tokio::task::spawn_blocking(move || engine(&profile)).await?;
                    match client {
                        Ok(c) => router.register(p.clone(), c),
                        Err(e) => eprintln!("{e}"),
                    }
                }
            } else {
                if selected.provider == TranslateProviderKind::YoudaoFree {
                    return Err("有道免 Key 仅用于截图一体化，请切换到其他翻译源".into());
                }
                let profile = selected.clone();
                let client = tokio::task::spawn_blocking(move || engine(&profile)).await??;
                router.register(selected.clone(), client);
            }
            router.translate_with_fallback(&req).await?
        };
        doc.actual_source = result.provider_id;
        for (i, t) in pending.into_iter().zip(result.translations) {
            cache_put(&selected.id, target, &s.paragraphs[i].source_text, &t);
            cache_put(&doc.actual_source, target, &s.paragraphs[i].source_text, &t);
            s.paragraphs[i].translated_text = t
        }
    }
    for p in &mut s.paragraphs {
        if target.starts_with("zh") {
            p.translated_text = normalize_cjk_punctuation(&p.translated_text);
        }
        if has_preserved_hanging_bullet(p) {
            let stripped = p
                .translated_text
                .trim_start()
                .trim_start_matches(|c: char| matches!(c, '•' | '·' | '●' | '○' | '▪' | '▸' | '◆' | '■' | '□' | '-' | '*'))
                .trim_start();
            if !stripped.is_empty() && stripped.len() != p.translated_text.len() {
                p.translated_text = stripped.to_string();
            }
        }
    }
    let translate_ms = tr_start.elapsed().as_millis();
    let tr_id = doc.actual_source.clone();
    let raster_start = Instant::now();
    let (output, font_gen) = tokio::task::spawn_blocking(move || {
        let s = &mut doc.session;
        s.selection = None;
        s.view_mode = OverlayViewMode::Translated;
        // Re-inpaint only translated paragraphs so empty/failed blocks keep original pixels
        // and `preserved_gutter` sees the exact final translated text.
        let base = analyze_and_inpaint_translated(&s.original_image, &mut s.paragraphs);
        let (img, generation) = with_fonts(|fonts, cache| {
            layout_and_rasterize(&base, &mut s.paragraphs, fonts, cache)
        });
        let truncated = s.paragraphs.iter().filter(|p| p.style.is_truncated).count();
        if truncated > 0 {
            eprintln!("[scano] layout warning: {truncated} paragraph(s) truncated");
        }
        s.inpainted_image = Arc::new(base);
        s.rendered_image = Arc::new(img);
        (Output::Image(Box::new(doc)), generation)
    }).await?;
    schedule_font_unload(font_gen);
    let raster_ms = raster_start.elapsed().as_millis();
    Ok((output, tr_id, translate_ms, raster_ms))
}

#[test]
fn complete_region_only() {
    let line = |t: &str| OcrLine { bbox: RectF::default(), text: t.into(), confidence: 1. };
    let regions = [scano_ocr::OcrRegionResult {
        lines: vec![line("one"), line("two")],
        source_text: "one two".into(),
        translated_text: Some("一二".into()),
        bbox: RectF::default(),
        line_height: None,
        layout_kind: None,
        layout_score: None,
    }];
    assert_eq!(region_translation(&regions[0].lines, &regions).as_deref(), Some("一二"));
    assert_eq!(region_translation(&[line("one")], &regions), None);
}

#[test]
fn local_ocr_engine_reused_singleton() {
    let a = local_ocr_engine();
    let b = local_ocr_engine();
    assert!(Arc::ptr_eq(&a, &b));
    let profile = OcrProfile::new("local-oar", OcrProviderKind::LocalOar);
    assert!(ocr_engine(&profile).is_ok());
}

#[test]
fn race_respects_enabled_profiles_only() {
    let mut cfg = AppConfig::default();
    // Default config enables volcengine + bing, NOT google.
    let volc = cfg
        .translate_profiles
        .iter()
        .find(|p| p.provider == TranslateProviderKind::VolcengineFree)
        .unwrap()
        .clone();
    let ids: Vec<String> = select_race_profiles(&cfg, &volc)
        .into_iter()
        .map(|p| p.id)
        .collect();
    assert_eq!(ids, vec!["volcengine", "bing"]);

    // Disabling bing leaves only volcengine (no extra providers synthesized).
    cfg.translate_profiles
        .retain(|p| p.provider != TranslateProviderKind::BingFree);
    let ids: Vec<String> = select_race_profiles(&cfg, &volc)
        .into_iter()
        .map(|p| p.id)
        .collect();
    assert_eq!(ids, vec!["volcengine"]);

    // Custom LLM selected never races free providers.
    let llm = TranslateProfile::new("my-llm", TranslateProviderKind::OpenAiCompat);
    cfg.translate_profiles.push(llm.clone());
    assert!(select_race_profiles(&cfg, &llm).is_empty());
}
