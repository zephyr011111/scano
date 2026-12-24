use super::{OcrEngine, OcrError, OcrLine, OcrOutput, OcrRegionResult, RectF};
use async_trait::async_trait;
use oar_ocr::{
    oarocr::{OAROCR, OAROCRBuilder},
    predictors::LayoutDetectionPredictor,
    processors::BoundingBox,
};
use std::{fs, io, path::{Path, PathBuf}, sync::{Arc, Mutex, OnceLock}, time::Duration};

const LIB: &str = if cfg!(windows) {"onnxruntime.dll"} else {"libonnxruntime.so"};
const WEBGPU_LIB: &str = "libonnxruntime_providers_webgpu.so";
const LAYOUT_MODEL: &str = "layout.onnx";
const FILES: [&str;4] = ["det.onnx", "rec.onnx", "dict.txt", LIB];
const VERSION_FILE: &str = "version.txt";
const PPOCRV6_TAG: &str = "pp-ocrv6-small";

pub fn default_ocr_models_dir() -> PathBuf {
    let home = std::env::home_dir().unwrap_or_default();
    if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(||home.join("AppData/Local")).join("Scano/models/ocr")
    } else {home.join(".local/share/scano/models/ocr")}
}

#[derive(Clone, Debug)]
pub struct LocalOcrStatus {
    pub models_dir: PathBuf,
    pub has_det: bool,
    pub has_rec: bool,
    pub has_dict: bool,
    pub dylib_path: Option<PathBuf>,
    pub total_bytes: u64,
    pub ready: bool,
    pub model_tag: String,
    pub accelerator: String,
}

fn size(path: &Path) -> u64 {
    path.metadata().ok().filter(|m|m.is_file()).map_or(0, |m|m.len())
}

fn system_lib() -> Option<PathBuf> {
    #[cfg(windows)]
    let dirs = std::env::var_os("SystemRoot").map(|p|PathBuf::from(p).join("System32")).into_iter();
    #[cfg(not(windows))]
    let dirs = ["/usr/lib64", "/usr/lib", "/usr/local/lib", "/usr/lib/x86_64-linux-gnu", "/usr/lib/aarch64-linux-gnu"].into_iter().map(PathBuf::from);
    dirs.map(|p|p.join(LIB)).find(|p|size(p) > 0)
}

pub fn inspect_local_ocr(dir: &Path) -> LocalOcrStatus {
    let sizes = FILES.map(|name|size(&dir.join(name)));
    let [has_det, has_rec, has_dict, local] = sizes.map(|n|n > 0);
    let dylib_path = local.then(||dir.join(LIB)).or_else(system_lib);
    let ready = has_det && has_rec && has_dict && dylib_path.is_some();
    let model_tag = match fs::read_to_string(dir.join(VERSION_FILE))
        .ok()
        .map(|s| s.trim().to_string())
        .as_deref()
    {
        Some(PPOCRV6_TAG) => "PP-OCRv6 Small".to_string(),
        Some(other) if !other.is_empty() => other.to_string(),
        _ if has_det && has_rec => "PP-OCRv5 (建议重新下载升级至 v6)".to_string(),
        _ => "未安装".to_string(),
    };
    let accelerator = if cfg!(windows) {
        if local { "DirectML GPU / CPU" } else { "CPU" }
    } else if has_cuda_provider(dir) {
        "CUDA GPU"
    } else if has_webgpu_provider(dir) && preferred_discrete_vulkan_icd().is_some() {
        "WebGPU (Vulkan 独显)"
    } else {
        "CPU"
    }
    .to_string();
    let webgpu_bytes = if cfg!(target_os = "linux") { size(&dir.join(WEBGPU_LIB)) } else { 0 };
    let layout_bytes = size(&dir.join(LAYOUT_MODEL));
    LocalOcrStatus {
        models_dir: dir.into(),
        has_det,
        has_rec,
        has_dict,
        total_bytes: sizes.iter().sum::<u64>() + webgpu_bytes + layout_bytes,
        ready,
        dylib_path,
        model_tag,
        accelerator,
    }
}

fn provider(e: impl std::fmt::Display) -> OcrError {
    OcrError::Provider(e.to_string())
}

fn ppocrv6_det_config() -> oar_ocr::predictors::TextDetectionConfig {
    oar_ocr::predictors::TextDetectionConfig {
        score_threshold: 0.3,
        box_threshold: 0.55,
        unclip_ratio: 1.5,
        max_candidates: 3000,
        limit_side_len: Some(64),
        limit_type: Some(oar_ocr::processors::LimitType::Min),
        max_side_len: Some(4000),
    }
}

fn build_with_ort_cfg(
    dir: &Path,
    ort_cfg: oar_ocr::core::config::OrtSessionConfig,
    batch_size: usize,
) -> Result<OAROCR, OcrError> {
    OAROCRBuilder::new(dir.join(FILES[0]), dir.join(FILES[1]), dir.join(FILES[2]))
        .ort_session(ort_cfg)
        .text_detection_config(ppocrv6_det_config())
        .region_batch_size(batch_size)
        .with_recognition_width_bucketing(true)
        .build()
        .map_err(provider)
}

/// Returns the Vulkan ICD manifest path of a discrete GPU on Linux (NVIDIA or AMD)
/// so the isolated `_ocr_worker` process can run WebGPU on the discrete GPU while
/// the main UI process stays locked to the integrated GPU.
pub fn preferred_discrete_vulkan_icd() -> Option<&'static str> {
    #[cfg(target_os = "linux")]
    {
        for icd in [
            "/usr/share/vulkan/icd.d/nvidia_icd.x86_64.json",
            "/usr/share/vulkan/icd.d/nvidia_icd.json",
        ] {
            if Path::new(icd).is_file()
                && (Path::new("/dev/nvidia0").exists()
                    || Path::new("/usr/lib64/libGLX_nvidia.so.0").exists()
                    || Path::new("/usr/lib/x86_64-linux-gnu/libGLX_nvidia.so.0").exists())
            {
                return Some(icd);
            }
        }
        for icd in [
            "/usr/share/vulkan/icd.d/radeon_icd.x86_64.json",
            "/usr/share/vulkan/icd.d/radeon_icd.json",
        ] {
            if Path::new(icd).is_file() && Path::new("/sys/module/amdgpu").exists() {
                return Some(icd);
            }
        }
        None
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

pub(crate) struct LoadedLocalOcr {
    ocr: OAROCR,
    layout: Option<LayoutDetectionPredictor>,
}

fn load_layout_predictor(dir: &Path, threads: usize) -> Option<LayoutDetectionPredictor> {
    let path = dir.join(LAYOUT_MODEL);
    if size(&path) == 0 {
        return None;
    }
    let cpu_cfg = oar_ocr::core::config::OrtSessionConfig::new()
        .with_execution_providers(vec![oar_ocr::core::config::OrtExecutionProvider::CPU])
        .with_intra_threads(threads)
        .with_inter_threads(1)
        .with_parallel_execution(false)
        .with_memory_pattern(true);
    match LayoutDetectionPredictor::builder()
        .model_name("pp_doclayout_m")
        .with_ort_config(cpu_cfg)
        .build(&path)
    {
        Ok(pred) => {
            eprintln!("[scano-ocr] loaded PP-DocLayout-M (ep=CPU, parallel with OCR)");
            Some(pred)
        }
        Err(e) => {
            eprintln!("[scano-ocr] optional PP-DocLayout-M load failed: {e}");
            None
        }
    }
}

pub(crate) fn load_with_ep(dir: &Path) -> Result<(LoadedLocalOcr, String), OcrError> {
    let status = inspect_local_ocr(dir);
    let Some(dylib) = status.dylib_path.filter(|_|status.ready) else {
        return Err(provider(format!("本地 OCR 资源缺失或为空，请下载 det.onnx、rec.onnx、dict.txt 和 {LIB} 到 {}", dir.display())))
    };
    let force_cpu = std::env::var("SCANO_OCR_EP")
        .ok()
        .is_some_and(|v| v.eq_ignore_ascii_case("cpu"));
    // Serialize first initialization, allowing a retry after a failed library load.
    static INIT: Mutex<OnceLock<()>>=Mutex::new(OnceLock::new());
    {
        let initialized = INIT.lock().map_err(provider)?;
        if initialized.get().is_none() {
            let env = ort::init_from(&dylib).map_err(provider)?.build().map_err(provider)?;
            #[cfg(target_os = "linux")]
            if !force_cpu && has_webgpu_provider(dir) {
                let webgpu_path = dir.join(WEBGPU_LIB);
                if let Err(e) = env.register_ep_library("webgpu", &webgpu_path) {
                    eprintln!("[scano-ocr] WebGPU EP plugin registration failed: {e}");
                }
            }
            oar_ocr::core::inference::set_ort_environment(env).map_err(provider)?;
            initialized.get_or_init(||());
        }
    }
    let logical = std::thread::available_parallelism().map_or(4, |n| n.get());
    let physical = (logical / 2).clamp(2, 6);

    let cpu_cfg = || {
        oar_ocr::core::config::OrtSessionConfig::new()
            .with_execution_providers(vec![oar_ocr::core::config::OrtExecutionProvider::CPU])
            .with_intra_threads(physical)
            .with_inter_threads(1)
            .with_parallel_execution(false)
            .with_memory_pattern(true)
    };

    if force_cpu {
        let ocr = build_with_ort_cfg(dir, cpu_cfg(), 8)?;
        let layout = load_layout_predictor(dir, physical);
        eprintln!("[scano-ocr] loaded {} (ep=CPU, threads={physical}, batch=8)", status.model_tag);
        return Ok((LoadedLocalOcr { ocr, layout }, "CPU".into()));
    }

    // Try GPU acceleration automatically:
    // - Windows: DirectML (resolved via probe)
    // - Linux: CUDA (if cuDNN + provider present), else WebGPU/Vulkan on discrete GPU
    // Cleanly fall back to tuned CPU execution if the GPU EP fails to initialize.
    let (gpu_cfg, ep_label) = {
        #[cfg(target_os = "linux")]
        {
            if has_cuda_provider(dir) {
                let mut cfg = oar_ocr::core::config::OrtSessionConfig::new()
                    .with_execution_providers(vec![
                        oar_ocr::core::config::OrtExecutionProvider::CUDA {
                            device_id: Some(0),
                            gpu_mem_limit: None,
                            arena_extend_strategy: None,
                            cudnn_conv_algo_search: None,
                            cudnn_conv_use_max_workspace: None,
                        },
                        oar_ocr::core::config::OrtExecutionProvider::CPU,
                    ])
                    .with_intra_threads(physical)
                    .with_inter_threads(1);
                cfg.arena_shrinkage = Some(true);
                (cfg, "CUDA")
            } else if has_webgpu_provider(dir) && preferred_discrete_vulkan_icd().is_some() {
                let cfg = oar_ocr::core::config::OrtSessionConfig::new()
                    .with_execution_providers(vec![
                        oar_ocr::core::config::OrtExecutionProvider::WebGPU,
                        oar_ocr::core::config::OrtExecutionProvider::CPU,
                    ])
                    .with_intra_threads(physical)
                    .with_inter_threads(1);
                (cfg, "WebGPU")
            } else {
                (cpu_cfg(), "CPU")
            }
        }
        #[cfg(not(target_os = "linux"))]
        {
            let cfg = oar_ocr::core::config::OrtSessionConfig::auto()
                .with_intra_threads(physical)
                .with_inter_threads(1)
                .resolve_auto();
            let label = if cfg
                .get_execution_providers()
                .iter()
                .any(|p| matches!(p, oar_ocr::core::config::OrtExecutionProvider::DirectML { .. }))
            {
                "DirectML"
            } else {
                "CPU"
            };
            (cfg, label)
        }
    };
    let uses_gpu = ep_label != "CPU";
    if uses_gpu && let Err(probe_err) = gpu_cfg.verify_execution_providers() {
        eprintln!("[scano-ocr] {ep_label} probe failed ({probe_err}), falling back to CPU");
        let ocr = build_with_ort_cfg(dir, cpu_cfg(), 8)?;
        let layout = load_layout_predictor(dir, physical);
        return Ok((LoadedLocalOcr { ocr, layout }, "CPU".into()));
    }
    let batch = if uses_gpu { 24 } else { 8 };
    match build_with_ort_cfg(dir, gpu_cfg, batch) {
        Ok(ocr) => {
            let layout = load_layout_predictor(dir, physical);
            eprintln!(
                "[scano-ocr] loaded {} (ep={ep_label}, threads={physical}, batch={batch})",
                status.model_tag
            );
            Ok((LoadedLocalOcr { ocr, layout }, ep_label.into()))
        }
        Err(gpu_err) if uses_gpu => {
            eprintln!("[scano-ocr] {ep_label} init failed ({gpu_err}), falling back to CPU");
            let ocr = build_with_ort_cfg(dir, cpu_cfg(), 8)?;
            let layout = load_layout_predictor(dir, physical);
            Ok((LoadedLocalOcr { ocr, layout }, "CPU".into()))
        }
        Err(e) => Err(e),
    }
}

fn load(dir: &Path) -> Result<LoadedLocalOcr, OcrError> {
    load_with_ep(dir).map(|(ocr, _)| ocr)
}

fn has_webgpu_provider(dir: &Path) -> bool {
    #[cfg(target_os = "linux")]
    {
        size(&dir.join(WEBGPU_LIB)) > 0
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = dir;
        false
    }
}

fn has_cuda_provider(dir: &Path) -> bool {
    #[cfg(target_os = "linux")]
    {
        let provider = dir.join("libonnxruntime_providers_cuda.so");
        let cudnn = ["/usr/lib64/libcudnn.so", "/usr/lib64/libcudnn.so.9", "/usr/lib/libcudnn.so"];
        size(&provider) > 0 && cudnn.iter().any(|p| size(Path::new(p)) > 0)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = dir;
        false
    }
}

fn rect(b: &BoundingBox) -> RectF {
    let (x, y, right, bottom) = b.aabb();
    RectF {x, y, w: right - x, h: bottom - y}
}

struct Inner<T = LoadedLocalOcr> {
    engine: Option<Arc<T>>, generation: u64
}

fn schedule_unload<T: Send+Sync+'static>(inner: &Arc<Mutex<Inner<T>>>, generation: u64, timeout: Duration) -> tokio::task::JoinHandle<()> {
    let weak = Arc::downgrade(inner);
    tokio::spawn(async move {
        tokio::time::sleep(timeout).await;
        tokio::task::spawn_blocking(move|| {
            if let Some(inner) = weak.upgrade() {
                let mut state = inner.lock().unwrap_or_else(|e|e.into_inner());
                if state.generation == generation {
                    state.engine = None;
                }
            }
        }).await.ok();
    })
}

pub struct LocalOarOcrEngine {
    models_dir: PathBuf,
    idle_timeout: Duration,
    inner: Arc<Mutex<Inner>>,
}
impl LocalOarOcrEngine {
    pub fn new(models_dir: PathBuf) -> Self {
        Self::with_idle_timeout(models_dir, Duration::from_secs(600))
    }
    pub fn with_idle_timeout(models_dir: PathBuf, idle_timeout: Duration) -> Self {
        Self {models_dir, idle_timeout, inner: Arc::new(Mutex::new(Inner {engine: None, generation: 0}))}
    }
    pub fn is_loaded(&self) -> bool {
        self.inner.lock().is_ok_and(|s|s.engine.is_some())
    }
    pub fn unload(&self) {
        if let Ok(mut state) = self.inner.lock() {
            state.engine = None;
            state.generation = state.generation.wrapping_add(1);
        }
    }
    /// Pre-loads the local OCR engine and runs a tiny dummy pass so GPU shaders
    /// and ONNX sessions are already warm before the user's first screenshot.
    pub async fn warmup(&self) {
        let dir = self.models_dir.clone();
        if !inspect_local_ocr(&dir).ready {
            return;
        }
        let inner = self.inner.clone();
        let timeout = self.idle_timeout;
        let _ = tokio::task::spawn_blocking(move || {
            let Ok(mut state) = inner.lock() else { return };
            if state.engine.is_none() {
                match load(&dir) {
                    Ok(ocr) => {
                        warmup_loaded(&ocr);
                        state.engine = Some(Arc::new(ocr));
                        state.generation = state.generation.wrapping_add(1);
                        schedule_unload(&inner, state.generation, timeout);
                    }
                    Err(e) => eprintln!("[scano-ocr] warmup failed: {e}"),
                }
            }
        })
        .await;
    }
    pub async fn recognize_rgb(&self, rgb: image::RgbImage) -> Result<OcrOutput, OcrError> {
        let inner = self.inner.clone();
        let dir = self.models_dir.clone();
        let timeout = self.idle_timeout;
        tokio::task::spawn_blocking(move || {
            let mut state = inner.lock().map_err(provider)?;
            if state.engine.is_none() {
                state.engine = Some(Arc::new(load(&dir)?));
            }
            let result = predict_rgb(state.engine.as_ref().unwrap(), rgb);
            state.generation = state.generation.wrapping_add(1);
            schedule_unload(&inner, state.generation, timeout);
            result
        })
        .await
        .map_err(provider)?
    }
}

pub(crate) fn predict_rgb_inner(loaded: &LoadedLocalOcr, rgb: image::RgbImage) -> Result<OcrOutput, OcrError> {
    predict_rgb(loaded, rgb)
}

fn overlap_ratio(line: RectF, region: RectF) -> f32 {
    let x0 = line.x.max(region.x);
    let y0 = line.y.max(region.y);
    let x1 = line.right().min(region.right());
    let y1 = line.bottom().min(region.bottom());
    let inter = (x1 - x0).max(0.0) * (y1 - y0).max(0.0);
    let area = (line.w * line.h).max(1.0);
    inter / area
}

pub(crate) fn warmup_loaded(loaded: &LoadedLocalOcr) {
    // Draw dark text-like strokes on white so BOTH det and rec GPU shaders compile.
    let mut img = image::RgbImage::from_pixel(160, 48, image::Rgb([255, 255, 255]));
    for y in 14..32 {
        for x in (16..140).step_by(6) {
            for dx in 0..3 {
                img.put_pixel(x + dx, y, image::Rgb([20, 20, 20]));
            }
        }
    }
    let _ = predict_rgb(loaded, img);
}

#[derive(Clone, Debug)]
struct LayoutCandidate {
    bbox: RectF,
    kind: String,
    score: f32,
}

fn is_leaf_text_kind(kind: &str) -> bool {
    matches!(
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
            | "number"
    )
}

fn sort_regions_reading_order(regions: &mut [OcrRegionResult]) {
    if regions.len() <= 1 {
        return;
    }
    // Check if regions split cleanly into 2 non-overlapping horizontal columns
    // (e.g. two-column document): read left column top-to-bottom, then right column.
    let mut xs: Vec<f32> = regions.iter().map(|r| r.bbox.x + r.bbox.w * 0.5).collect();
    xs.sort_by(f32::total_cmp);
    let mid = xs[xs.len() / 2];
    let left_cnt = regions.iter().filter(|r| r.bbox.right() <= mid).count();
    let right_cnt = regions.iter().filter(|r| r.bbox.x >= mid).count();
    let crossing = regions
        .iter()
        .filter(|r| r.bbox.x < mid && r.bbox.right() > mid)
        .count();
    if left_cnt >= 2 && right_cnt >= 2 && crossing == 0 {
        regions.sort_by(|a, b| {
            let col_a = usize::from(a.bbox.x >= mid);
            let col_b = usize::from(b.bbox.x >= mid);
            col_a
                .cmp(&col_b)
                .then_with(|| a.bbox.y.total_cmp(&b.bbox.y))
                .then_with(|| a.bbox.x.total_cmp(&b.bbox.x))
        });
    } else {
        regions.sort_by(|a, b| {
            a.bbox
                .y
                .total_cmp(&b.bbox.y)
                .then_with(|| a.bbox.x.total_cmp(&b.bbox.x))
        });
    }
}

fn build_layout_regions(
    lines: &[OcrLine],
    candidates: &[LayoutCandidate],
) -> Vec<OcrRegionResult> {
    if lines.is_empty() || candidates.is_empty() {
        return Vec::new();
    }
    let mut buckets: Vec<(&LayoutCandidate, Vec<OcrLine>)> = candidates
        .iter()
        .map(|c| (c, Vec::new()))
        .collect();
    let mut assigned = 0usize;
    let mut unassigned = Vec::new();
    for line in lines {
        // Prefer compact leaf text boxes over enclosing container boxes (e.g. `table`).
        let pick = |leaf_only: bool| {
            buckets
                .iter()
                .enumerate()
                .filter(|(_, (c, _))| !leaf_only || is_leaf_text_kind(&c.kind))
                .map(|(i, (c, _))| (i, overlap_ratio(line.bbox, c.bbox), (c.bbox.w * c.bbox.h).max(1.0), c.score))
                .filter(|&(_, ratio, _, _)| ratio >= 0.45)
                .max_by(|a, b| {
                    // Within 0.08 coverage, prefer tighter (smaller area) box, then higher score.
                    if (a.1 - b.1).abs() <= 0.08 {
                        b.2.total_cmp(&a.2).then_with(|| a.3.total_cmp(&b.3))
                    } else {
                        a.1.total_cmp(&b.1)
                    }
                })
                .map(|(i, _, _, _)| i)
        };
        if let Some(idx) = pick(true).or_else(|| pick(false)) {
            buckets[idx].1.push(line.clone());
            assigned += 1;
        } else {
            unassigned.push(line.clone());
        }
    }
    let leaf_cnt = candidates.iter().filter(|c| is_leaf_text_kind(&c.kind)).count();
    let container_cnt = candidates.len() - leaf_cnt;
    eprintln!(
        "[scano-ocr] layout=ok elements={} (leaf={} container={}) assigned={}/{} unassigned={}",
        candidates.len(),
        leaf_cnt,
        container_cnt,
        assigned,
        lines.len(),
        unassigned.len()
    );
    // Require layout regions to cover at least 70% of detected lines; otherwise fall back
    // to geometric clustering so screenshots of non-document UI are never fragmented.
    if assigned * 10 < lines.len() * 7 {
        return Vec::new();
    }
    let mut regions: Vec<OcrRegionResult> = Vec::new();
    for (cand, mut rlines) in buckets {
        if rlines.is_empty() {
            continue;
        }
        rlines.sort_by(|a, b| a.bbox.y.total_cmp(&b.bbox.y).then(a.bbox.x.total_cmp(&b.bbox.x)));
        let source_text = rlines
            .iter()
            .map(|l| l.text.trim())
            .collect::<Vec<_>>()
            .join(" ");
        regions.push(OcrRegionResult {
            bbox: cand.bbox,
            source_text,
            translated_text: None,
            lines: rlines,
            line_height: None,
            layout_kind: Some(cand.kind.clone()),
            layout_score: Some(cand.score),
        });
    }
    // Group all uncovered lines into a single "unassigned" bucket so the caller
    // clusters continuous uncovered lines together instead of shattering them.
    if !unassigned.is_empty() {
        unassigned.sort_by(|a, b| a.bbox.y.total_cmp(&b.bbox.y).then(a.bbox.x.total_cmp(&b.bbox.x)));
        let bbox = unassigned
            .iter()
            .map(|l| l.bbox)
            .reduce(|a, b| {
                let x = a.x.min(b.x);
                let y = a.y.min(b.y);
                RectF {
                    x,
                    y,
                    w: a.right().max(b.right()) - x,
                    h: a.bottom().max(b.bottom()) - y,
                }
            })
            .unwrap_or_default();
        let source_text = unassigned
            .iter()
            .map(|l| l.text.trim())
            .collect::<Vec<_>>()
            .join(" ");
        regions.push(OcrRegionResult {
            bbox,
            source_text,
            translated_text: None,
            lines: unassigned,
            line_height: None,
            layout_kind: Some("unassigned".into()),
            layout_score: None,
        });
    }
    sort_regions_reading_order(&mut regions);
    regions
}

fn predict_rgb(loaded: &LoadedLocalOcr, rgb: image::RgbImage) -> Result<OcrOutput, OcrError> {
    let mut out = OcrOutput {provider_id: "local-oar".into(), ..Default::default()};
    let t0 = std::time::Instant::now();
    let (ocr_res, ocr_ms, layout_candidates, layout_ms) = if let Some(layout_pred) = &loaded.layout {
        let rgb_for_layout = rgb.clone();
        std::thread::scope(|s| {
            let layout_handle = s.spawn(move || {
                let tl = std::time::Instant::now();
                let cands = layout_pred.predict(&[rgb_for_layout]).ok().map(|res| {
                    res.elements
                        .into_iter()
                        .next()
                        .unwrap_or_default()
                        .into_iter()
                        .filter(|el| {
                            !matches!(
                                el.element_type.as_str(),
                                "image" | "figure" | "seal" | "chart"
                            )
                        })
                        .map(|el| LayoutCandidate {
                            bbox: rect(&el.bbox),
                            kind: el.element_type,
                            score: el.score,
                        })
                        .collect::<Vec<_>>()
                });
                (cands.unwrap_or_default(), tl.elapsed().as_millis())
            });
            let to = std::time::Instant::now();
            let ocr_res = loaded.ocr.predict(&[rgb]);
            let ocr_ms = to.elapsed().as_millis();
            let (cands, layout_ms) = layout_handle.join().unwrap_or_default();
            (ocr_res, ocr_ms, cands, layout_ms)
        })
    } else {
        let to = std::time::Instant::now();
        let ocr_res = loaded.ocr.predict(&[rgb]);
        (ocr_res, to.elapsed().as_millis(), Vec::new(), 0)
    };
    for page in ocr_res.map_err(provider)? {
        for region in page.text_regions {
            let Some(text) = region.text.filter(|s|!s.trim().is_empty()) else {
                continue
            };
            let bbox = rect(&region.bounding_box);
            let line = OcrLine {bbox, text: text.to_string(), confidence: region.confidence.unwrap_or_default()};
            out.lines.push(line);
        }
    }
    if !layout_candidates.is_empty() {
        out.regions = build_layout_regions(&out.lines, &layout_candidates);
    }
    eprintln!(
        "[scano-ocr] stages: ocr={ocr_ms}ms layout={layout_ms}ms total={}ms lines={} regions={}",
        t0.elapsed().as_millis(),
        out.lines.len(),
        out.regions.len()
    );
    Ok(out)
}

#[async_trait]
impl OcrEngine for LocalOarOcrEngine {
    async fn recognize(&self, image_bytes: &[u8], _from: &str, _to: &str) -> Result<OcrOutput, OcrError> {
        if !self.is_loaded() && !inspect_local_ocr(&self.models_dir).ready {
            return Err(provider(format!(
                "本地 OCR 资源缺失或为空，请下载 det.onnx、rec.onnx、dict.txt 和 {LIB} 到 {}",
                self.models_dir.display()
            )));
        }
        let data = image_bytes.to_vec();
        let rgb = tokio::task::spawn_blocking(move || {
            image::load_from_memory(&data).map_err(provider).map(|img| img.into_rgb8())
        })
        .await
        .map_err(provider)??;
        self.recognize_rgb(rgb).await
    }
}

const MODELS_V6: &str = "https://www.modelscope.cn/api/v1/models/greatv/oar-ocr/repo?Revision=master&FilePath=";
const DOWNLOAD_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
const ORT_VERSION: &str = "1.24.4";
#[cfg(windows)]
const ORT_DIRECTML_VERSION: &str = "1.22.1";
#[cfg(target_os = "linux")]
fn webgpu_wheel_url() -> Option<&'static str> {
    match std::env::consts::ARCH {
        "x86_64" => Some("https://files.pythonhosted.org/packages/98/57/656e7b4071d754674fc9f749bcd9dc0229efc685b084ca71932a34d7cad4/onnxruntime_ep_webgpu-0.6.0-py3-none-manylinux_2_28_x86_64.whl"),
        "aarch64" => Some("https://files.pythonhosted.org/packages/0b/03/9386f307447c5805774f8a870bd1eb0e853db0848a3213d419e17f6f113c/onnxruntime_ep_webgpu-0.6.0-py3-none-manylinux_2_28_aarch64.whl"),
        _ => None,
    }
}

#[cfg(not(windows))]
fn runtime_package() -> Result<String, OcrError> {
    let platform = match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => "linux-x64",
        ("linux", "aarch64") => "linux-aarch64",
        _ => return Err(provider("当前平台不支持自动下载 ONNX Runtime")),
    };
    Ok(format!("onnxruntime-{platform}-{ORT_VERSION}"))
}

#[cfg(windows)]
fn runtime_package() -> Result<String, OcrError> {
    let rid = match std::env::consts::ARCH {
        "x86_64" => "win-x64",
        "aarch64" => "win-arm64",
        "x86" => "win-x86",
        _ => return Err(provider("当前架构不支持自动下载 DirectML ONNX Runtime")),
    };
    Ok(format!("runtimes/{rid}/native/{LIB}"))
}

#[cfg(not(windows))]
fn extract_runtime(data: &[u8], package: &str, out: &mut fs::File) -> io::Result<()> {
    if package.ends_with(".whl") {
        let mut archive = zip::ZipArchive::new(io::Cursor::new(data))
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
        for i in 0..archive.len() {
            let mut entry = archive
                .by_index(i)
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
            let name = entry.name().replace('\\', "/");
            if name.ends_with(&format!("/{WEBGPU_LIB}")) || name == WEBGPU_LIB {
                io::copy(&mut entry, out)?;
                return Ok(());
            }
        }
        return Err(io::Error::new(io::ErrorKind::InvalidData, "missing libonnxruntime_providers_webgpu.so in wheel"));
    }
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(data));
    for entry in archive.entries()?{
        let mut entry = entry?;
        if !entry.header().entry_type().is_file() {
            continue
        }
        let path = entry.path()?;
        let name = path.file_name().and_then(|s|s.to_str()).unwrap_or_default();
        if name == LIB || name.starts_with("libonnxruntime.so.") {
            io::copy(&mut entry, out)?;
            return Ok(())
        }
    }
    Err(io::Error::new(io::ErrorKind::InvalidData, "missing libonnxruntime.so"))
}

#[cfg(windows)]
fn extract_runtime(data: &[u8], target_entry: &str, out: &mut fs::File) -> io::Result<()> {
    let mut archive = zip::ZipArchive::new(io::Cursor::new(data))
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
        let name = entry.name().replace('\\', "/");
        if name.eq_ignore_ascii_case(target_entry) || name.ends_with(&format!("/{LIB}")) {
            io::copy(&mut entry, out)?;
            return Ok(());
        }
    }
    Err(io::Error::new(io::ErrorKind::InvalidData, "missing onnxruntime.dll in archive"))
}

fn install(dir: &Path, name: &str, data: &[u8], package: Option<&str>) -> io::Result<()> {
    use std::io::Write;
    let part = dir.join(format!("{name}.part"));
    let _ = fs::remove_file(&part);
    let mut file = fs::File::create_new(&part)?;
    let result = (move|| {
        if let Some(package) = package {
            extract_runtime(data, package, &mut file)?
        } else {
            file.write_all(data)?
        }
        if file.metadata()?.len() == 0 {
            return Err(io::Error::other("empty OCR asset"))
        }
        file.sync_all()?;
        drop(file);
        Ok(())
    })().and_then(|()|fs::rename(&part, dir.join(name)));
    if result.is_err() {
        let _ = fs::remove_file(part);
    }
    result
}

pub async fn download_local_ocr_assets(dir: &Path) -> Result<LocalOcrStatus, OcrError> {
    let package = runtime_package()?;
    #[cfg(windows)]
    let runtime = format!(
        "https://api.nuget.org/v3-flatcontainer/microsoft.ml.onnxruntime.directml/{ORT_DIRECTML_VERSION}/microsoft.ml.onnxruntime.directml.{ORT_DIRECTML_VERSION}.nupkg"
    );
    #[cfg(not(windows))]
    let runtime = format!(
        "https://github.com/microsoft/onnxruntime/releases/download/v{ORT_VERSION}/{package}.tgz"
    );
    tokio::fs::create_dir_all(dir).await.map_err(provider)?;
    let client = crate::apply_proxy(
        reqwest::Client::builder()
            .user_agent(DOWNLOAD_UA)
            .timeout(Duration::from_secs(300)),
    )
    .build()?;
    for (name, url) in FILES.into_iter().zip([
        format!("{MODELS_V6}pp-ocrv6_small_det.onnx"),
        format!("{MODELS_V6}pp-ocrv6_small_rec.onnx"),
        format!("{MODELS_V6}ppocrv6_dict.txt"),
        runtime,
    ]) {
        let data = client.get(url).send().await?.error_for_status()?.bytes().await?;
        let dest = dir.to_owned();
        let archive = (name == LIB).then(|| package.clone());
        tokio::task::spawn_blocking(move || install(&dest, name, &data, archive.as_deref()))
            .await
            .map_err(provider)?
            .map_err(provider)?;
    }
    #[cfg(target_os = "linux")]
    if let Some(wheel_url) = webgpu_wheel_url() {
        match client.get(wheel_url).send().await.and_then(|r| r.error_for_status()) {
            Ok(resp) => match resp.bytes().await {
                Ok(data) => {
                    let dest = dir.to_owned();
                    let res = tokio::task::spawn_blocking(move || {
                        install(&dest, WEBGPU_LIB, &data, Some("webgpu.whl"))
                    })
                    .await;
                    if let Err(e) = res.map_err(provider).and_then(|r| r.map_err(provider)) {
                        eprintln!("[scano-ocr] optional WebGPU EP install failed: {e}");
                    }
                }
                Err(e) => eprintln!("[scano-ocr] optional WebGPU EP download failed: {e}"),
            },
            Err(e) => eprintln!("[scano-ocr] optional WebGPU EP fetch failed: {e}"),
        }
    }
    // Download optional PP-DocLayout-M model (~22 MB) for AI visual paragraph segmentation.
    match client
        .get(format!("{MODELS_V6}pp-doclayout-m.onnx"))
        .send()
        .await
        .and_then(|r| r.error_for_status())
    {
        Ok(resp) => match resp.bytes().await {
            Ok(data) => {
                let dest = dir.to_owned();
                let res = tokio::task::spawn_blocking(move || {
                    install(&dest, LAYOUT_MODEL, &data, None)
                })
                .await;
                if let Err(e) = res.map_err(provider).and_then(|r| r.map_err(provider)) {
                    eprintln!("[scano-ocr] optional PP-DocLayout-M install failed: {e}");
                }
            }
            Err(e) => eprintln!("[scano-ocr] optional PP-DocLayout-M download failed: {e}"),
        },
        Err(e) => eprintln!("[scano-ocr] optional PP-DocLayout-M fetch failed: {e}"),
    }
    let _ = tokio::fs::write(dir.join(VERSION_FILE), PPOCRV6_TAG).await;
    Ok(inspect_local_ocr(dir))
}

pub fn clear_local_ocr_assets(dir: &Path) -> io::Result<()> {
    for name in FILES.into_iter().chain([VERSION_FILE, WEBGPU_LIB, LAYOUT_MODEL]) {
        for path in [dir.join(name), dir.join(format!("{name}.part"))]{
            match fs::remove_file(path) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
                _ => {}
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn temp() -> PathBuf {
        std::env::temp_dir().join(uuid::Uuid::new_v4().to_string())
    }
    #[test]
    fn inspect_and_clear() {
        let dir = temp();
        fs::create_dir(&dir).unwrap();
        assert!(!inspect_local_ocr(&dir).ready);
        for name in FILES {
            install(&dir, name, b"abc", None).unwrap();
        }
        let s = inspect_local_ocr(&dir);
        assert!(s.ready && s.has_det && s.has_rec && s.has_dict);
        assert_eq!(s.total_bytes, 12);
        assert_eq!(s.dylib_path, Some(dir.join(LIB)));
        fs::write(dir.join("keep"), b"other").unwrap();
        clear_local_ocr_assets(&dir).unwrap();
        assert_eq!(inspect_local_ocr(&dir).total_bytes, 0);
        assert!(dir.join("keep").exists());
        fs::remove_dir_all(dir).unwrap();
    }
    #[tokio::test]
    async fn missing_models() {
        let engine = LocalOarOcrEngine::new(temp());
        assert!(!engine.is_loaded());
        assert!(matches!(engine.recognize(&[], "", "").await, Err(OcrError::Provider(msg)) if msg.contains("det.onnx")));
        assert!(!engine.is_loaded());
    }
    #[test]
    fn rotated_bounds() {
        use oar_ocr::processors::Point;
        let b = BoundingBox::new(vec![Point::new(2., 1.), Point::new(7., 3.), Point::new(5., 8.), Point::new(0., 6.)]);
        let r = rect(&b);
        assert_eq!((r.x, r.y, r.w, r.h), (0., 1., 7., 7.));
    }
    #[tokio::test]
    async fn idle_generation() {
        let inner = Arc::new(Mutex::new(Inner {engine: Some(Arc::new(())), generation: 1}));
        let timeout = Duration::from_millis(5);
        let old = schedule_unload(&inner, 1, timeout);
        inner.lock().unwrap().generation += 1;
        old.await.unwrap();
        assert!(inner.lock().unwrap().engine.is_some());
        schedule_unload(&inner, 2, timeout).await.unwrap();
        assert!(inner.lock().unwrap().engine.is_none());
    }

    #[cfg(not(windows))]
    #[test]
    fn runtime_archive() {
        use flate2::{Compression, write::GzEncoder};
        let mut tar = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::fast()));
        let mut link = tar::Header::new_gnu();
        link.set_entry_type(tar::EntryType::Symlink);
        link.set_size(0);
        tar.append_link(&mut link, "lib/libonnxruntime.so", "libonnxruntime.so.1").unwrap();
        let mut header = tar::Header::new_gnu();
        header.set_size(3);
        tar.append_data(&mut header, "lib/libonnxruntime.so.1", &b"abc"[..]).unwrap();
        let data = tar.into_inner().unwrap().finish().unwrap();
        let dir = temp();
        fs::create_dir(&dir).unwrap();
        install(&dir, LIB, &data, Some("test")).unwrap();
        assert!(install(&dir, LIB, b"bad", Some("test")).is_err());
        assert_eq!(fs::read(dir.join(LIB)).unwrap(), b"abc");
        assert!(!dir.join(format!("{LIB}.part")).exists());
        fs::remove_dir_all(dir).unwrap();
    }
}
