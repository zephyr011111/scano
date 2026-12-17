use cosmic_text::{FontSystem, SwashCache};
use image::{
    ColorType, ImageEncoder, RgbaImage,
    codecs::png::{CompressionType, FilterType, PngEncoder},
};
use scano_core::{config::*, layout::*, model::*};
use scano_ocr::{OcrEngine, OcrRouter, YoudaoFreeOcrClient};
use scano_platform::secrets::SystemSecretStore;
use scano_translate::*;
use std::{io::Cursor, sync::{Arc, Mutex, OnceLock}};

type Error = Box<dyn std::error::Error + Send + Sync>;
const TARGET: &str = "zh-CHS";
// T1, section on image translation. The OCR client supplies clientele=deskdict.
const IMAGE_TRANSLATE_SECRET: &str = "VPaHE3kX_vl4BhgYiu2n";

#[derive(Debug,Clone)]
pub struct Document {
    pub session: TranslationOverlaySession,
    integrated: Vec<Option<String>>,
    pub actual_source: String,
    pub ocr_offline: bool,
}
impl Document {
    pub fn new(session: TranslationOverlaySession,
        integrated: Vec<Option<String>>) -> Self {
        Self { session, integrated, actual_source: String::new(), ocr_offline: false }
    }
}
#[derive(Clone,Debug)]
pub enum Output { Text(String), Image(Box<Document>), }

pub async fn process(screen: Arc<RgbaImage>, [x, y, w, h]: [u32; 4],
    ocr_only: bool, cfg: Arc<AppConfig>, index: usize)
    -> Result<Output, Error> {
    let (original, png) =
        tokio::task::spawn_blocking(move || -> Result<_, image::ImageError>
                            {
                                let img =
                                    image::imageops::crop_imm(&*screen, x, y, w, h).to_image();
                                let mut buf = Cursor::new(Vec::new());
                                PngEncoder::new_with_quality(
                                    &mut buf,
                                    CompressionType::Fast,
                                    FilterType::NoFilter,
                                )
                                .write_image(img.as_raw(), img.width(), img.height(), ColorType::Rgba8.into())?;
                                Ok((Arc::new(img), buf.into_inner()))
                            }).await??;
    let mut router = OcrRouter::default();
    let mut profiles = cfg.ocr_profiles.clone();
    profiles.sort_by_key(|p| p.id != cfg.default_ocr_id);
    let has_local_oar = profiles.iter().any(|p| p.provider == OcrProviderKind::LocalOar);
    for p in profiles {
        let profile = p.clone();
        match tokio::task::spawn_blocking(move || ocr_engine(&profile)).await? {
            Ok(client) => router.register(p,client),
            Err(e) => eprintln!("OCR {}: {e}",p.id),
        }
    }
    if !has_local_oar {
        let ready = tokio::task::spawn_blocking(|| {
            scano_ocr::inspect_local_ocr(&scano_ocr::default_ocr_models_dir()).ready
        }).await?;
        if ready {
            router.register(
                OcrProfile::new("local-oar", OcrProviderKind::LocalOar),
                local_ocr_engine(),
            );
        }
    }
    let mut out = router.recognize(&png, "auto", TARGET).await?;
    let ocr_offline = out.provider_id == "local-oar"
        || cfg.ocr_profiles.iter().any(|p| p.id == out.provider_id && p.provider == OcrProviderKind::LocalOar);
    out.lines.retain(|l| !l.text.trim().is_empty());
    if out.lines.is_empty() { return Err("未识别到文字".into()) }
    if ocr_only {
        out.lines.sort_by(|a, b|
                a.bbox.y.total_cmp(&b.bbox.y).then(a.bbox.x.total_cmp(&b.bbox.x)));
        return Ok(Output::Text(out.lines.into_iter().map(|l|
                                    l.text).collect::<Vec<_>>().join("\n")))
    }
    let doc = tokio::task::spawn_blocking(move || {
        let has_region_lines = out
            .regions
            .iter()
            .any(|r| r.lines.iter().any(|l| !l.text.trim().is_empty()));
        let (mut paragraphs, integrated) = if has_region_lines {
            let mut paragraphs = Vec::new();
            let mut integrated = Vec::new();
            for region in &out.regions {
                let mut sub = cluster_lines_to_paragraphs(region.lines.clone(), &original);
                if sub.is_empty() {
                    continue;
                }
                let region_tr = if sub.len() == 1 {
                    region
                        .translated_text
                        .as_deref()
                        .filter(|s| !s.trim().is_empty())
                        .map(str::to_owned)
                } else {
                    None
                };
                for mut p in sub.drain(..) {
                    p.id = paragraphs.len() as u32;
                    paragraphs.push(p);
                    integrated.push(region_tr.clone());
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
        let base = Arc::new(analyze_and_inpaint(&original, &mut paragraphs));
        let mut doc = Document::new(TranslationOverlaySession {
            image_width: w,
            image_height: h,
            dpi_scale: 1.,
            original_image: original,
            inpainted_image: base.clone(),
            rendered_image: base,
            view_mode: OverlayViewMode::Translated,
            paragraphs,
            hovered_para_id: None,
            selection: None,
        }, integrated);
        doc.ocr_offline = ocr_offline;
        doc
    }).await?;
    if doc.session.paragraphs.is_empty() {
        return Err("未找到有效文字区域".into())
    }
    translate(doc, cfg, index).await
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

fn local_ocr_engine() -> Arc<scano_ocr::LocalOarOcrEngine> {
    static ENGINE: OnceLock<Arc<scano_ocr::LocalOarOcrEngine>> = OnceLock::new();
    ENGINE
        .get_or_init(|| Arc::new(scano_ocr::LocalOarOcrEngine::new(scano_ocr::default_ocr_models_dir())))
        .clone()
}

fn cached_youdao_ocr() -> Result<Arc<dyn OcrEngine>, Error> {
    static CLIENT: OnceLock<Arc<YoudaoFreeOcrClient>> = OnceLock::new();
    if let Some(c) = CLIENT.get() {
        return Ok(c.clone());
    }
    let c = Arc::new(YoudaoFreeOcrClient::new(IMAGE_TRANSLATE_SECRET.into())?);
    let _ = CLIENT.set(c.clone());
    Ok(c)
}

fn cached_google() -> Result<Arc<dyn Translator>, Error> {
    static CLIENT: OnceLock<Arc<GoogleFreeTranslator>> = OnceLock::new();
    if let Some(c) = CLIENT.get() {
        return Ok(c.clone());
    }
    let c = Arc::new(GoogleFreeTranslator::new()?);
    let _ = CLIENT.set(c.clone());
    Ok(c)
}

fn cached_bing() -> Result<Arc<dyn Translator>, Error> {
    static CLIENT: OnceLock<Arc<BingFreeTranslator>> = OnceLock::new();
    if let Some(c) = CLIENT.get() {
        return Ok(c.clone());
    }
    let c = Arc::new(BingFreeTranslator::new()?);
    let _ = CLIENT.set(c.clone());
    Ok(c)
}

fn font_cache() -> &'static Mutex<(FontSystem, SwashCache)> {
    static FONTS: OnceLock<Mutex<(FontSystem, SwashCache)>> = OnceLock::new();
    FONTS.get_or_init(|| Mutex::new((FontSystem::new(), SwashCache::new())))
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
        GoogleFree | BingFree | YoudaoFree | LocalLlama | LocalNmt => Ok(None),
        _ => SystemSecretStore.get(&format!("translate/{}",p.id)),
    }
}

pub(crate) fn engine(p: &TranslateProfile) -> Result<Arc<dyn Translator>, Error> {
    match p.provider {
        TranslateProviderKind::GoogleFree => return cached_google(),
        TranslateProviderKind::BingFree => return cached_bing(),
        _ => {}
    }
    let secret = secret(p)?;
    let (profile,prompt) = crate::settings::split_prompt(p);
    let engine = scano_translate::build_translator(&profile,secret.as_deref())
        .ok_or("翻译源不可用，请检查类型、地址、模型和凭据")?;
    // The shared factory currently hard-codes an empty system prompt.
    if profile.provider == TranslateProviderKind::OpenAiCompat && !prompt.is_empty() {
        return Ok(Arc::new(OpenAiCompatTranslator::new(profile.endpoint.as_deref().ok_or("缺少地址")?,
            secret.unwrap_or_default(),profile.model.ok_or("缺少模型")?,prompt)?))
    }
    Ok(engine)
}

pub async fn translate(mut doc: Document, cfg: Arc<AppConfig>, index: usize)
    -> Result<Output, Error> {
    let selected =
        cfg.translate_profiles.get(index).ok_or("没有翻译源")?;
    doc.actual_source = selected.id.clone();
    let s = &mut doc.session;
    let mut pending = Vec::new();
    for (i, p) in s.paragraphs.iter_mut().enumerate() {
        if selected.provider == TranslateProviderKind::YoudaoFree &&
                let Some(text) = &doc.integrated[i] {
            p.translated_text = text.clone()
        } else { pending.push(i) }
    }
    if !pending.is_empty() {
        let mut router = TranslateRouter::default();
        for p in std::iter::once(selected).chain(cfg.translate_profiles.iter().filter(|p| p.id != selected.id)) {
            if p.provider == TranslateProviderKind::YoudaoFree { continue }
            let profile = p.clone();
            let client =
                tokio::task::spawn_blocking(move || engine(&profile)).await?;
            match client {
                Ok(c) => router.register(p.clone(), c),
                Err(e) => eprintln!("{e}"),
            }
        }
        let req =
            TranslateRequest {
                texts: pending.iter().map(|&i|
                            s.paragraphs[i].source_text.clone()).collect(),
                from: "auto".into(),
                to: TARGET.into(),
            };
        let result = router.translate_with_fallback(&req).await?;
        doc.actual_source = result.provider_id;
        for (i, t) in pending.into_iter().zip(result.translations) {
            s.paragraphs[i].translated_text = t
        }
    }
    Ok(tokio::task::spawn_blocking(move || {
        let s = &mut doc.session;
        s.selection = None;
        s.view_mode = OverlayViewMode::Translated;
        let mut guard = font_cache().lock().unwrap_or_else(|e| e.into_inner());
        let (ref mut fonts, ref mut cache) = *guard;
        s.rendered_image = Arc::new(layout_and_rasterize(
            &s.inpainted_image, &mut s.paragraphs, fonts, cache,
        ));
        Output::Image(Box::new(doc))
    }).await?)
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
