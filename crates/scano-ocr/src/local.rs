use super::{OcrEngine, OcrError, OcrLine, OcrOutput, OcrRegionResult, RectF, onnx_opt};
use async_trait::async_trait;
use oar_ocr::{
    predictors::{LayoutDetectionPredictor, TextDetectionPredictor},
    processors::{BoundingBox, CTCLabelDecode},
    utils::BBoxCrop,
};
use ort::{
    session::{Session, builder::GraphOptimizationLevel},
    value::Tensor,
};
use rayon::prelude::*;
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActiveOcrBackend {
    pub label: String,
    pub gpu_accelerated: bool,
}

fn active_backend_slot() -> &'static Mutex<Option<ActiveOcrBackend>> {
    static SLOT: std::sync::OnceLock<Mutex<Option<ActiveOcrBackend>>> = std::sync::OnceLock::new();
    SLOT.get_or_init(|| Mutex::new(None))
}

pub fn active_ocr_backend() -> Option<ActiveOcrBackend> {
    active_backend_slot().lock().ok().and_then(|g| g.clone())
}

pub(crate) fn record_active_backend(label: impl Into<String>, gpu_accelerated: bool) {
    if let Ok(mut guard) = active_backend_slot().lock() {
        *guard = Some(ActiveOcrBackend {
            label: label.into(),
            gpu_accelerated,
        });
    }
}

pub(crate) fn record_worker_backend(ep: &str) {
    let (label, gpu) = match ep {
        "CUDA" => ("已开启 GPU 加速 (CUDA)".into(), true),
        "WebGPU" => ("已开启 GPU 加速 (WebGPU 独显)".into(), true),
        "DirectML" => ("已开启 GPU 加速 (DirectML)".into(), true),
        "CPU" => ("未开启 GPU 加速 (CPU)".into(), false),
        other => (other.to_string(), !other.starts_with("CPU")),
    };
    record_active_backend(label, gpu);
}

pub fn clear_active_ocr_backend() {
    if let Ok(mut guard) = active_backend_slot().lock() {
        *guard = None;
    }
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
    pub needs_update: bool,
    pub model_tag: String,
    pub accelerator: String,
}

fn size(path: &Path) -> u64 {
    path.metadata().ok().filter(|m|m.is_file()).map_or(0, |m|m.len())
}

fn system_lib() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        // Never fall back to Windows inbox System32\onnxruntime.dll (older API without DirectML EP).
        None
    }
    #[cfg(not(windows))]
    {
        let dirs = ["/usr/lib64", "/usr/lib", "/usr/local/lib", "/usr/lib/x86_64-linux-gnu", "/usr/lib/aarch64-linux-gnu"]
            .into_iter()
            .map(PathBuf::from);
        dirs.map(|p| p.join(LIB)).find(|p| size(p) > 0)
    }
}

fn pe_machine_from_bytes(header: &[u8]) -> Option<u16> {
    if header.len() < 0x40 || &header[0..2] != b"MZ" {
        return None;
    }
    let pe_off = u32::from_le_bytes(header[0x3C..0x40].try_into().ok()?) as usize;
    if header.len() < pe_off + 6 || &header[pe_off..pe_off + 4] != b"PE\0\0" {
        return None;
    }
    Some(u16::from_le_bytes(header[pe_off + 4..pe_off + 6].try_into().ok()?))
}

fn expected_pe_machine(arch: &str) -> Option<u16> {
    match arch {
        "x86_64" => Some(0x8664),
        "aarch64" => Some(0xAA64),
        "x86" => Some(0x014C),
        _ => None,
    }
}

/// Verifies that a Windows PE DLL matches the host CPU architecture so a stale
/// wrong-arch DLL (e.g. win-arm64 extracted on win-x64) is automatically flagged for update.
fn pe_dll_matches_host_arch(path: &Path) -> bool {
    use std::io::Read;
    let Some(expected) = expected_pe_machine(std::env::consts::ARCH) else {
        return true;
    };
    let Ok(mut f) = fs::File::open(path) else {
        return false;
    };
    let mut buf = [0u8; 4096];
    let Ok(n) = f.read(&mut buf) else {
        return false;
    };
    pe_machine_from_bytes(&buf[..n]) == Some(expected)
}

pub fn inspect_local_ocr(dir: &Path) -> LocalOcrStatus {
    let sizes = FILES.map(|name|size(&dir.join(name)));
    let [has_det, has_rec, has_dict, local] = sizes.map(|n|n > 0);
    let dylib_path = local.then(||dir.join(LIB)).or_else(system_lib);
    let ready = has_det && has_rec && has_dict && dylib_path.is_some();
    let arch_mismatch = cfg!(windows) && local && !pe_dll_matches_host_arch(&dir.join(LIB));
    let version_tag = fs::read_to_string(dir.join(VERSION_FILE))
        .ok()
        .map(|s| s.trim().to_string());
    let model_tag = match version_tag.as_deref() {
        Some(PPOCRV6_TAG) => "PP-OCRv6 Small".to_string(),
        Some(other) if !other.is_empty() => other.to_string(),
        _ if has_det && has_rec => "PP-OCRv5 (建议升级至新版)".to_string(),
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
    let needs_update =
        ready && (arch_mismatch || version_tag.as_deref() != Some(PPOCRV6_TAG) || layout_bytes == 0);
    LocalOcrStatus {
        models_dir: dir.into(),
        has_det,
        has_rec,
        has_dict,
        total_bytes: sizes.iter().sum::<u64>() + webgpu_bytes + layout_bytes,
        ready,
        needs_update,
        dylib_path,
        model_tag,
        accelerator,
    }
}

fn provider(e: impl std::fmt::Display) -> OcrError {
    OcrError::Provider(e.to_string())
}

/// Detection long-side cap: keeps 1080p/2K screenshots lossless while cutting
/// 4K full-screen DBNet compute by ~60%+. Recognition crops always come from the
/// original full-resolution RGB buffer so small-text accuracy is unaffected.
const DET_MAX_SIDE_LEN: u32 = 1920;

/// Fixed recognition width ladder (multiples of 64/128) so WebGPU / DirectML
/// buffer pools and compiled shaders stay warm across screenshots with varying
/// line lengths, while preventing a single very long line from inflating padding
/// for short lines.
const REC_HEIGHT: usize = 48;
const REC_MAX_WIDTH: usize = 3200;
const REC_WIDTH_BUCKETS: [usize; 8] = [320, 480, 640, 896, 1280, 1600, 2048, REC_MAX_WIDTH];

fn ppocrv6_det_config() -> oar_ocr::predictors::TextDetectionConfig {
    oar_ocr::predictors::TextDetectionConfig {
        score_threshold: 0.3,
        box_threshold: 0.55,
        unclip_ratio: 1.5,
        max_candidates: 3000,
        limit_side_len: Some(64),
        limit_type: Some(oar_ocr::processors::LimitType::Min),
        max_side_len: Some(DET_MAX_SIDE_LEN),
    }
}

fn bucket_width_for(resized_w: usize) -> usize {
    for &b in &REC_WIDTH_BUCKETS {
        if resized_w <= b {
            return b;
        }
    }
    REC_MAX_WIDTH
}

fn resized_rec_width(w: u32, h: u32) -> usize {
    let ratio = w as f32 / h.max(1) as f32;
    ((REC_HEIGHT as f32 * ratio).ceil() as usize).clamp(1, REC_MAX_WIDTH)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RecEp {
    Cpu,
    #[cfg(target_os = "linux")]
    Cuda,
    #[cfg(target_os = "linux")]
    WebGpu,
    #[cfg(windows)]
    DirectMl,
}

struct FastRecognizer {
    session: Mutex<Session>,
    input_name: String,
    chars: Vec<char>,
    blank_index: usize,
    gpu_argmax: bool,
    max_batch: usize,
}

impl FastRecognizer {
    fn build_session(
        env: &ort::environment::Environment,
        model_path: &Path,
        ep: RecEp,
        threads: usize,
    ) -> Result<Session, OcrError> {
        #[cfg(windows)]
        let opt_level = if ep == RecEp::DirectMl {
            // Avoid ORT_ENABLE_ALL layout transformations that can hang DirectML on dynamic shapes.
            GraphOptimizationLevel::Level1
        } else {
            GraphOptimizationLevel::All
        };
        #[cfg(not(windows))]
        let opt_level = GraphOptimizationLevel::All;

        let mut builder = Session::builder(env)
            .map_err(provider)?
            .with_optimization_level(opt_level)
            .map_err(provider)?
            .with_intra_threads(threads)
            .map_err(provider)?
            .with_inter_threads(1)
            .map_err(provider)?;

        match ep {
            RecEp::Cpu => {
                builder = builder
                    .with_parallel_execution(false)
                    .map_err(provider)?
                    .with_memory_pattern(true)
                    .map_err(provider)?;
            }
            #[cfg(target_os = "linux")]
            RecEp::Cuda => {
                builder = builder
                    .with_execution_providers([
                        ort::ep::CUDA::default().with_device_id(0).build(),
                        ort::ep::CPU::default().build(),
                    ])
                    .map_err(provider)?;
            }
            #[cfg(target_os = "linux")]
            RecEp::WebGpu => {
                builder = builder
                    .with_execution_providers([
                        ort::ep::WebGPU::default()
                            .with_storage_buffer_cache_mode(ort::ep::webgpu::BufferCacheMode::Bucket)
                            .with_uniform_buffer_cache_mode(ort::ep::webgpu::BufferCacheMode::Bucket)
                            .with_validation_mode(ort::ep::webgpu::ValidationMode::Disabled)
                            .build(),
                        ort::ep::CPU::default().build(),
                    ])
                    .map_err(provider)?;
            }
            #[cfg(windows)]
            RecEp::DirectMl => {
                // DirectML requires sequential execution and disabled memory patterns;
                // error_on_failure prevents silent fallback to CPU inside ORT.
                builder = builder
                    .with_parallel_execution(false)
                    .map_err(provider)?
                    .with_memory_pattern(false)
                    .map_err(provider)?
                    .with_execution_providers([
                        ort::ep::DirectML::default()
                            .with_device_id(0)
                            .build()
                            .error_on_failure(),
                    ])
                    .map_err(provider)?;
            }
        }
        builder.commit_from_file(model_path).map_err(provider)
    }

    fn load(
        env: &ort::environment::Environment,
        dir: &Path,
        ep: RecEp,
        threads: usize,
        max_batch: usize,
    ) -> Result<Self, OcrError> {
        let dict_raw = fs::read_to_string(dir.join(FILES[2])).map_err(provider)?;
        let dict_lines: Vec<String> = dict_raw.lines().map(str::to_owned).collect();
        let decoder = CTCLabelDecode::from_string_list(Some(&dict_lines), true, false);
        let chars = decoder.get_character_list().to_vec();
        let blank_index = decoder.get_blank_index();

        // Skip GPU-ArgMax on DirectML (large 18k-class ArgMax/ReduceMax can hang DML drivers);
        // keep it enabled on Linux WebGPU/CUDA where it delivers a verified 23-27% speedup.
        #[cfg(windows)]
        let ep_supports_argmax = !matches!(ep, RecEp::Cpu | RecEp::DirectMl);
        #[cfg(not(windows))]
        let ep_supports_argmax = ep != RecEp::Cpu;
        let try_argmax = ep_supports_argmax
            && !std::env::var("SCANO_OCR_NO_ARGMAX").is_ok_and(|v| v == "1");
        let (session, gpu_argmax) = if try_argmax
            && let Some(argmax_path) = onnx_opt::ensure_rec_argmax_model(dir)
        {
            match Self::build_session(env, &argmax_path, ep, threads) {
                Ok(s) if s.outputs().len() == 2 => (s, true),
                Ok(_) => (
                    Self::build_session(env, &dir.join(FILES[1]), ep, threads)?,
                    false,
                ),
                Err(e) => {
                    eprintln!("[scano-ocr] GPU-ArgMax rec session failed ({e}), falling back to raw rec.onnx");
                    (
                        Self::build_session(env, &dir.join(FILES[1]), ep, threads)?,
                        false,
                    )
                }
            }
        } else {
            (
                Self::build_session(env, &dir.join(FILES[1]), ep, threads)?,
                false,
            )
        };

        let input_name = session
            .inputs()
            .first()
            .map(|i| i.name().to_owned())
            .unwrap_or_else(|| "x".into());

        Ok(Self {
            session: Mutex::new(session),
            input_name,
            chars,
            blank_index,
            gpu_argmax,
            max_batch: max_batch.max(1),
        })
    }

    fn decode_row(&self, indices: &[usize], probs: &[f32]) -> (String, f32) {
        let mut text = String::new();
        let mut score_sum = 0.0f32;
        let mut count = 0usize;
        let mut prev = usize::MAX;
        for (t, (&idx, &prob)) in indices.iter().zip(probs.iter()).enumerate() {
            if idx != self.blank_index && (t == 0 || idx != prev) {
                if let Some(&ch) = self.chars.get(idx) {
                    text.push(ch);
                    score_sum += prob;
                    count += 1;
                }
            }
            prev = idx;
        }
        let score = if count > 0 {
            score_sum / count as f32
        } else {
            0.0
        };
        (text, score)
    }

    fn run_bucket(&self, crops: &[&image::RgbImage], bucket_w: usize) -> Result<Vec<(String, f32)>, OcrError> {
        let batch = crops.len();
        if batch == 0 {
            return Ok(Vec::new());
        }
        let plane = REC_HEIGHT * bucket_w;
        let image_len = 3 * plane;
        let mut data = vec![0.0f32; batch * image_len];

        data.par_chunks_mut(image_len)
            .zip(crops.par_iter())
            .for_each(|(dst, img)| {
                let rw = resized_rec_width(img.width(), img.height()).min(bucket_w);
                let resized = image::imageops::resize(
                    *img,
                    rw as u32,
                    REC_HEIGHT as u32,
                    image::imageops::FilterType::Triangle,
                );
                let raw = resized.as_raw();
                let (c0, rest) = dst.split_at_mut(plane);
                let (c1, c2) = rest.split_at_mut(plane);
                const SCALE: f32 = 2.0 / 255.0;
                for y in 0..REC_HEIGHT {
                    let src_row = &raw[y * rw * 3..(y + 1) * rw * 3];
                    let dst_off = y * bucket_w;
                    let r0 = &mut c0[dst_off..dst_off + rw];
                    let r1 = &mut c1[dst_off..dst_off + rw];
                    let r2 = &mut c2[dst_off..dst_off + rw];
                    for x in 0..rw {
                        let px = &src_row[x * 3..x * 3 + 3];
                        // PaddleOCR PP-OCRv6 expects BGR normalized to [-1, 1].
                        r0[x] = f32::from(px[2]) * SCALE - 1.0;
                        r1[x] = f32::from(px[1]) * SCALE - 1.0;
                        r2[x] = f32::from(px[0]) * SCALE - 1.0;
                    }
                }
            });

        let input = Tensor::from_array(([batch, 3, REC_HEIGHT, bucket_w], data)).map_err(provider)?;
        let mut session = self.session.lock().map_err(provider)?;
        let outputs = session
            .run(ort::inputs![self.input_name.as_str() => input])
            .map_err(provider)?;

        if self.gpu_argmax {
            let (idx_shape, idx_data) = outputs[onnx_opt::CTC_INDICES_OUTPUT]
                .try_extract_tensor::<i64>()
                .map_err(provider)?;
            let (_, max_data) = outputs[onnx_opt::CTC_MAXIMA_OUTPUT]
                .try_extract_tensor::<f32>()
                .map_err(provider)?;
            let b_out = idx_shape.first().copied().unwrap_or(0) as usize;
            let seq_len = idx_shape.get(1).copied().unwrap_or(0) as usize;
            let expected = b_out.saturating_mul(seq_len);
            if idx_data.len() < expected || max_data.len() < expected {
                return Err(provider(format!(
                    "GPU-ArgMax output length mismatch: idx={} max={} expected={expected}",
                    idx_data.len(),
                    max_data.len()
                )));
            }
            let mut results = Vec::with_capacity(b_out);
            let mut row_idx = vec![0usize; seq_len];
            for b in 0..b_out {
                let off = b * seq_len;
                for t in 0..seq_len {
                    row_idx[t] = idx_data[off + t].max(0) as usize;
                }
                results.push(self.decode_row(&row_idx, &max_data[off..off + seq_len]));
            }
            Ok(results)
        } else {
            let (shape, logits) = outputs[0].try_extract_tensor::<f32>().map_err(provider)?;
            if shape.len() != 3 {
                return Err(provider(format!("unexpected rec output shape {shape:?}")));
            }
            let (b_out, seq_len, vocab) = (shape[0] as usize, shape[1] as usize, shape[2] as usize);
            let results: Vec<(String, f32)> = (0..b_out)
                .into_par_iter()
                .map(|b| {
                    let mut row_idx = Vec::with_capacity(seq_len);
                    let mut row_prob = Vec::with_capacity(seq_len);
                    let base = b * seq_len * vocab;
                    for t in 0..seq_len {
                        let slice = &logits[base + t * vocab..base + (t + 1) * vocab];
                        let mut best_i = 0usize;
                        let mut best_v = f32::NEG_INFINITY;
                        for (i, &v) in slice.iter().enumerate() {
                            if v > best_v {
                                best_v = v;
                                best_i = i;
                            }
                        }
                        row_idx.push(best_i);
                        row_prob.push(best_v);
                    }
                    self.decode_row(&row_idx, &row_prob)
                })
                .collect();
            Ok(results)
        }
    }

    fn recognize_crops(&self, crops: &[&image::RgbImage]) -> Result<Vec<(String, f32)>, OcrError> {
        if crops.is_empty() {
            return Ok(Vec::new());
        }
        let mut buckets: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for (i, crop) in crops.iter().enumerate() {
            let rw = resized_rec_width(crop.width(), crop.height());
            buckets.entry(bucket_width_for(rw)).or_default().push(i);
        }
        // Coalesce tiny adjacent buckets (e.g., 1-2 lines at 480px next to 640px)
        // to minimize WebGPU/DirectML per-dispatch latency while bounding padding
        // overhead to <= 1.5x width.
        let mut merged: Vec<(usize, Vec<usize>)> = Vec::with_capacity(buckets.len());
        for (bw, idxs) in buckets {
            if let Some((prev_w, prev_idxs)) = merged.last_mut() {
                if bw * 2 <= *prev_w * 3
                    && prev_idxs.len() + idxs.len() <= self.max_batch
                    && (prev_idxs.len() <= 3 || idxs.len() <= 3)
                {
                    *prev_w = bw;
                    prev_idxs.extend(idxs);
                    continue;
                }
            }
            merged.push((bw, idxs));
        }
        let mut out = vec![(String::new(), 0.0f32); crops.len()];
        for (bucket_w, indices) in merged {
            for chunk in indices.chunks(self.max_batch) {
                let refs: Vec<&image::RgbImage> = chunk.iter().map(|&i| crops[i]).collect();
                let res = self.run_bucket(&refs, bucket_w)?;
                for (&orig_idx, item) in chunk.iter().zip(res) {
                    out[orig_idx] = item;
                }
            }
        }
        Ok(out)
    }

    fn warmup_buckets(&self) {
        // Pre-compile GPU shaders for the two most frequent width buckets (320 & 640).
        let dummy = image::RgbImage::from_pixel(160, 48, image::Rgb([240, 240, 240]));
        let _ = self.run_bucket(&[&dummy], 320);
        let _ = self.run_bucket(&[&dummy], 640);
    }
}

fn build_det_predictor(
    dir: &Path,
    ort_cfg: oar_ocr::core::config::OrtSessionConfig,
) -> Result<TextDetectionPredictor, OcrError> {
    TextDetectionPredictor::builder()
        .with_config(ppocrv6_det_config())
        .with_ort_config(ort_cfg)
        .build(dir.join(FILES[0]))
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
    det: TextDetectionPredictor,
    rec: FastRecognizer,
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
    let res = load_with_ep_inner(dir);
    if let Err(ref e) = res {
        record_active_backend(format!("本地识别加载失败（已回退云端）：{e}"), false);
    }
    res
}

static ORT_ENV: Mutex<Option<ort::environment::Environment>> = Mutex::new(None);

/// Returns `true` if ONNX Runtime has already been dynamically loaded into this process.
pub fn ort_runtime_loaded() -> bool {
    ORT_ENV.lock().is_ok_and(|g| g.is_some())
}

fn load_with_ep_inner(dir: &Path) -> Result<(LoadedLocalOcr, String), OcrError> {
    let status = inspect_local_ocr(dir);
    let Some(dylib) = status.dylib_path.filter(|_|status.ready) else {
        return Err(provider(format!("本地 OCR 资源缺失或为空，请下载 det.onnx、rec.onnx、dict.txt 和 {LIB} 到 {}", dir.display())))
    };
    let force_cpu = std::env::var("SCANO_OCR_EP")
        .ok()
        .is_some_and(|v| v.eq_ignore_ascii_case("cpu"));
    // Serialize first initialization, allowing a retry after a failed library load.
    let env = {
        let mut guard = ORT_ENV.lock().map_err(provider)?;
        if let Some(existing) = guard.as_ref() {
            existing.clone()
        } else {
            let env = ort::init_from(&dylib).map_err(provider)?.build().map_err(provider)?;
            #[cfg(target_os = "linux")]
            if !force_cpu && has_webgpu_provider(dir) {
                let webgpu_path = dir.join(WEBGPU_LIB);
                if let Err(e) = env.register_ep_library("webgpu", &webgpu_path) {
                    eprintln!("[scano-ocr] WebGPU EP plugin registration failed: {e}");
                }
            }
            oar_ocr::core::inference::set_ort_environment(env.clone()).map_err(provider)?;
            *guard = Some(env.clone());
            env
        }
    };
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
        let det = build_det_predictor(dir, cpu_cfg())?;
        let rec = FastRecognizer::load(&env, dir, RecEp::Cpu, physical, 8)?;
        let layout = load_layout_predictor(dir, physical);
        eprintln!(
            "[scano-ocr] loaded {} (ep=CPU, threads={physical}, batch=8, gpu_argmax={})",
            status.model_tag, rec.gpu_argmax
        );
        record_active_backend("未开启 GPU 加速 (CPU)", false);
        return Ok((LoadedLocalOcr { det, rec, layout }, "CPU".into()));
    }

    // Try GPU acceleration automatically:
    // - Windows: DirectML (resolved via probe)
    // - Linux: CUDA (if cuDNN + provider present), else WebGPU/Vulkan on discrete GPU
    // Cleanly fall back to tuned CPU execution if the GPU EP fails to initialize.
    let (gpu_cfg, rec_ep, ep_label) = {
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
                (cfg, RecEp::Cuda, "CUDA")
            } else if has_webgpu_provider(dir) && preferred_discrete_vulkan_icd().is_some() {
                let cfg = oar_ocr::core::config::OrtSessionConfig::new()
                    .with_execution_providers(vec![
                        oar_ocr::core::config::OrtExecutionProvider::WebGPU,
                        oar_ocr::core::config::OrtExecutionProvider::CPU,
                    ])
                    .with_intra_threads(physical)
                    .with_inter_threads(1);
                (cfg, RecEp::WebGpu, "WebGPU")
            } else {
                (cpu_cfg(), RecEp::Cpu, "CPU")
            }
        }
        #[cfg(windows)]
        {
            // Explicitly configure DirectML with sequential execution, disabled memory
            // patterns, and Level1 (basic) optimization to prevent dynamic-shape hangs
            // and excessive D3D12 heap growth.
            let cfg = oar_ocr::core::config::OrtSessionConfig::new()
                .with_execution_providers(vec![
                    oar_ocr::core::config::OrtExecutionProvider::DirectML { device_id: Some(0) },
                    oar_ocr::core::config::OrtExecutionProvider::CPU,
                ])
                .with_optimization_level(oar_ocr::core::config::OrtGraphOptimizationLevel::Level1)
                .with_intra_threads(physical)
                .with_inter_threads(1)
                .with_parallel_execution(false)
                .with_memory_pattern(false);
            (cfg, RecEp::DirectMl, "DirectML")
        }
        #[cfg(not(any(target_os = "linux", windows)))]
        {
            (cpu_cfg(), RecEp::Cpu, "CPU")
        }
    };
    let uses_gpu = ep_label != "CPU";
    if uses_gpu && let Err(probe_err) = gpu_cfg.verify_execution_providers() {
        eprintln!("[scano-ocr] {ep_label} probe failed ({probe_err}), falling back to CPU");
        let det = build_det_predictor(dir, cpu_cfg())?;
        let rec = FastRecognizer::load(&env, dir, RecEp::Cpu, physical, 8)?;
        let layout = load_layout_predictor(dir, physical);
        record_active_backend(format!("未开启 GPU 加速 (已回退 CPU：{probe_err})"), false);
        return Ok((LoadedLocalOcr { det, rec, layout }, "CPU".into()));
    }
    let batch = if cfg!(windows) {
        // Keep Windows DirectML batch compact to bound D3D12 staging/logits memory.
        8
    } else if uses_gpu {
        24
    } else {
        8
    };
    let build_gpu = || -> Result<(TextDetectionPredictor, FastRecognizer), OcrError> {
        let det = build_det_predictor(dir, gpu_cfg.clone())?;
        let rec = FastRecognizer::load(&env, dir, rec_ep, physical, batch)?;
        Ok((det, rec))
    };
    match build_gpu() {
        Ok((det, rec)) => {
            let layout = load_layout_predictor(dir, physical);
            eprintln!(
                "[scano-ocr] loaded {} (ep={ep_label}, threads={physical}, batch={batch}, gpu_argmax={}, det_cap={DET_MAX_SIDE_LEN})",
                status.model_tag, rec.gpu_argmax
            );
            if uses_gpu {
                record_active_backend(format!("已开启 GPU 加速 ({ep_label})"), true);
            } else {
                record_active_backend("未开启 GPU 加速 (CPU)", false);
            }
            Ok((LoadedLocalOcr { det, rec, layout }, ep_label.into()))
        }
        Err(gpu_err) if uses_gpu => {
            eprintln!("[scano-ocr] {ep_label} init failed ({gpu_err}), falling back to CPU");
            let det = build_det_predictor(dir, cpu_cfg())?;
            let rec = FastRecognizer::load(&env, dir, RecEp::Cpu, physical, 8)?;
            let layout = load_layout_predictor(dir, physical);
            record_active_backend(format!("未开启 GPU 加速 (已回退 CPU：{gpu_err})"), false);
            Ok((LoadedLocalOcr { det, rec, layout }, "CPU".into()))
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
        clear_active_ocr_backend();
    }
    /// Pre-loads the local OCR engine and runs a tiny dummy pass so GPU shaders
    /// and ONNX sessions are already warm before the user's first screenshot.
    pub async fn warmup(&self) {
        let dir = self.models_dir.clone();
        let status = inspect_local_ocr(&dir);
        if !status.ready || status.needs_update {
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
    pub async fn recognize_rgb_streaming<F>(
        &self,
        rgb: image::RgbImage,
        mut on_partial: F,
    ) -> Result<OcrOutput, OcrError>
    where
        F: FnMut(OcrOutput) + Send + 'static,
    {
        let inner = self.inner.clone();
        let dir = self.models_dir.clone();
        let timeout = self.idle_timeout;
        tokio::task::spawn_blocking(move || {
            let mut state = inner.lock().map_err(provider)?;
            if state.engine.is_none() {
                state.engine = Some(Arc::new(load(&dir)?));
            }
            let result = predict_rgb_streaming_inner(
                state.engine.as_ref().unwrap(),
                rgb,
                Some(&mut on_partial),
            );
            state.generation = state.generation.wrapping_add(1);
            schedule_unload(&inner, state.generation, timeout);
            result
        })
        .await
        .map_err(provider)?
    }
}

pub(crate) fn predict_rgb_inner(loaded: &LoadedLocalOcr, rgb: image::RgbImage) -> Result<OcrOutput, OcrError> {
    predict_rgb_streaming_inner(loaded, rgb, None)
}

pub(crate) fn predict_rgb_streaming_inner(
    loaded: &LoadedLocalOcr,
    rgb: image::RgbImage,
    on_partial: Option<&mut dyn FnMut(OcrOutput)>,
) -> Result<OcrOutput, OcrError> {
    predict_rgb_with_stream(loaded, rgb, on_partial)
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
    // Draw dark text-like strokes on white so DET, common REC buckets (320 & 640),
    // and layout sessions compile shaders during drag-selection.
    let mut img = image::RgbImage::from_pixel(160, 48, image::Rgb([255, 255, 255]));
    for y in 14..32 {
        for x in (16..140).step_by(6) {
            for dx in 0..3 {
                img.put_pixel(x + dx, y, image::Rgb([20, 20, 20]));
            }
        }
    }
    let _ = predict_rgb_with_stream(loaded, img, None);
    #[cfg(not(windows))]
    loaded.rec.warmup_buckets();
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

fn find_vertical_cut(regions: &[OcrRegionResult]) -> Option<f32> {
    if regions.len() <= 1 {
        return None;
    }
    let mut intervals: Vec<(f32, f32)> = regions
        .iter()
        .map(|r| (r.bbox.x, r.bbox.right()))
        .collect();
    intervals.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)));
    let mut best_gap = 0.0_f32;
    let mut split_x: Option<f32> = None;
    let mut cur_max_r = intervals[0].1;
    for &(left, right) in &intervals[1..] {
        if left > cur_max_r {
            let gap = left - cur_max_r;
            let mid = (cur_max_r + left) * 0.5;
            let left_cnt = regions.iter().filter(|r| r.bbox.right() <= mid).count();
            let right_cnt = regions.iter().filter(|r| r.bbox.x >= mid).count();
            if left_cnt >= 1
                && right_cnt >= 1
                && left_cnt + right_cnt == regions.len()
                && gap > best_gap
            {
                best_gap = gap;
                split_x = Some(mid);
            }
        }
        cur_max_r = cur_max_r.max(right);
    }
    split_x
}

fn find_horizontal_cut(regions: &[OcrRegionResult]) -> Option<f32> {
    if regions.len() <= 1 {
        return None;
    }
    let mut intervals: Vec<(f32, f32)> = regions
        .iter()
        .map(|r| (r.bbox.y, r.bbox.bottom()))
        .collect();
    intervals.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)));
    // Prefer the horizontal cut that peels off a small cross-column bridge (top banner
    // or bottom footnote) so the largest remaining partition unlocks a vertical column cut.
    let mut cur_max_b = intervals[0].1;
    let mut first_cut: Option<f32> = None;
    let mut best_unlock: Option<(usize, f32)> = None;
    for &(top, bottom) in &intervals[1..] {
        if top > cur_max_b {
            let mid = (cur_max_b + top) * 0.5;
            let (upper, lower): (Vec<_>, Vec<_>) = regions
                .iter()
                .cloned()
                .partition(|r| r.bbox.bottom() <= mid);
            if !upper.is_empty()
                && !lower.is_empty()
                && upper.len() + lower.len() == regions.len()
            {
                if first_cut.is_none() {
                    first_cut = Some(mid);
                }
                let mut unlocked = 0usize;
                if find_vertical_cut(&upper).is_some() {
                    unlocked = unlocked.max(upper.len());
                }
                if find_vertical_cut(&lower).is_some() {
                    unlocked = unlocked.max(lower.len());
                }
                if unlocked > 0 && best_unlock.is_none_or(|(bl, _)| unlocked > bl) {
                    best_unlock = Some((unlocked, mid));
                }
            }
        }
        cur_max_b = cur_max_b.max(bottom);
    }
    best_unlock.map(|(_, m)| m).or(first_cut)
}

/// Assigns deterministic integer horizontal band indices via a vertical sweep,
/// guaranteeing a strict weak ordering for Rust's driftsort.
fn assign_band_indices(rects: &[RectF]) -> Vec<usize> {
    if rects.is_empty() {
        return Vec::new();
    }
    let mut order: Vec<usize> = (0..rects.len()).collect();
    order.sort_by(|&a, &b| {
        let cy_a = rects[a].y + rects[a].h * 0.5;
        let cy_b = rects[b].y + rects[b].h * 0.5;
        cy_a.total_cmp(&cy_b)
            .then_with(|| rects[a].y.total_cmp(&rects[b].y))
            .then_with(|| rects[a].x.total_cmp(&rects[b].x))
    });
    let mut bands = vec![0usize; rects.len()];
    let mut band_idx = 0usize;
    let first = rects[order[0]];
    let mut band_top = first.y;
    let mut band_bottom = first.bottom();
    let mut band_min_h = first.h.max(1.0);
    bands[order[0]] = 0;
    for &idx in &order[1..] {
        let b = rects[idx];
        let ov_y = (band_bottom.min(b.bottom()) - band_top.max(b.y)).max(0.0);
        let min_h = band_min_h.min(b.h.max(1.0));
        if ov_y >= 0.45 * min_h {
            bands[idx] = band_idx;
            band_top = band_top.min(b.y);
            band_bottom = band_bottom.max(b.bottom());
            band_min_h = band_min_h.min(b.h.max(1.0));
        } else {
            band_idx += 1;
            bands[idx] = band_idx;
            band_top = b.y;
            band_bottom = b.bottom();
            band_min_h = b.h.max(1.0);
        }
    }
    bands
}

fn is_rtl_script_char(c: char) -> bool {
    matches!(
        c as u32,
        0x0590..=0x05FF
            | 0x0600..=0x06FF
            | 0x0750..=0x077F
            | 0x08A0..=0x08FF
            | 0xFB50..=0xFDFF
            | 0xFE70..=0xFEFF
    )
}

fn sort_ocr_lines_reading_order(lines: &mut [OcrLine]) {
    if lines.len() <= 1 {
        return;
    }
    let rects: Vec<RectF> = lines.iter().map(|l| l.bbox).collect();
    let bands = assign_band_indices(&rects);
    let max_band = bands.iter().copied().max().unwrap_or(0);
    let mut band_rtl = vec![false; max_band + 1];
    for b in 0..=max_band {
        let mut rtl = 0usize;
        let mut ltr = 0usize;
        for (i, l) in lines.iter().enumerate() {
            if bands[i] != b {
                continue;
            }
            for c in l.text.chars() {
                if is_rtl_script_char(c) {
                    rtl += 1;
                } else if c.is_alphabetic() {
                    ltr += 1;
                }
            }
        }
        band_rtl[b] = rtl > 0 && rtl >= ltr;
    }
    let mut keyed: Vec<(usize, OcrLine)> = lines
        .iter()
        .cloned()
        .enumerate()
        .map(|(i, l)| (bands[i], l))
        .collect();
    keyed.sort_by(|(ba, a), (bb, b)| {
        ba.cmp(bb).then_with(|| {
            if band_rtl[*ba] {
                b.bbox
                    .x
                    .total_cmp(&a.bbox.x)
                    .then_with(|| a.bbox.y.total_cmp(&b.bbox.y))
            } else {
                a.bbox
                    .x
                    .total_cmp(&b.bbox.x)
                    .then_with(|| a.bbox.y.total_cmp(&b.bbox.y))
            }
        })
    });
    for (dst, (_, src)) in lines.iter_mut().zip(keyed) {
        *dst = src;
    }
}

/// Deterministic recursive XY-Cut supporting full-width banners/titles above or below
/// 2/3/N columns (including single-region columns), falling back to a band-indexed
/// strict total order when overlapping boxes prevent a clean cut.
fn sort_regions_reading_order(regions: &mut [OcrRegionResult]) {
    if regions.len() <= 1 {
        return;
    }
    // Check vertical column gutters first: full-width headers/footers span the gutter
    // so they prevent a vertical cut and automatically trigger the horizontal cut below;
    // once peeled off, column bodies split cleanly into vertical columns (even when
    // paragraph vertical gaps exceed the column gutter).
    if let Some(mid_x) = find_vertical_cut(regions) {
        let (mut left, mut right): (Vec<_>, Vec<_>) = regions
            .iter()
            .cloned()
            .partition(|r| r.bbox.right() <= mid_x);
        sort_regions_reading_order(&mut left);
        sort_regions_reading_order(&mut right);
        left.extend(right);
        regions.clone_from_slice(&left);
    } else if let Some(mid_y) = find_horizontal_cut(regions) {
        let (mut top, mut bottom): (Vec<_>, Vec<_>) = regions
            .iter()
            .cloned()
            .partition(|r| r.bbox.bottom() <= mid_y);
        sort_regions_reading_order(&mut top);
        sort_regions_reading_order(&mut bottom);
        top.extend(bottom);
        regions.clone_from_slice(&top);
    } else {
        let rects: Vec<RectF> = regions.iter().map(|r| r.bbox).collect();
        let bands = assign_band_indices(&rects);
        let mut keyed: Vec<(usize, OcrRegionResult)> = regions
            .iter()
            .cloned()
            .enumerate()
            .map(|(i, r)| (bands[i], r))
            .collect();
        keyed.sort_by(|(ba, a), (bb, b)| {
            ba.cmp(bb)
                .then_with(|| a.bbox.x.total_cmp(&b.bbox.x))
                .then_with(|| a.bbox.y.total_cmp(&b.bbox.y))
        });
        for (dst, (_, src)) in regions.iter_mut().zip(keyed) {
            *dst = src;
        }
    }
}

fn is_drop_cap_candidate_line(line: &OcrLine) -> bool {
    let trimmed = line.text.trim();
    let mut chars = trimmed.chars();
    let Some(ch) = chars.next() else {
        return false;
    };
    chars.next().is_none() && ch.is_alphanumeric() && line.bbox.w <= line.bbox.h.max(1.0) * 1.6
}

fn is_body_leaf_kind(kind: &str) -> bool {
    matches!(kind, "text" | "abstract" | "aside_text" | "footnote")
}

fn bucket_body_metrics(lines: &[OcrLine]) -> Option<(f32, RectF)> {
    let multi_hs: Vec<f32> = lines
        .iter()
        .filter(|l| l.text.trim().chars().count() >= 2 && l.bbox.h > 0.0)
        .map(|l| l.bbox.h)
        .collect();
    if multi_hs.len() < 2 {
        return None;
    }
    let mut hs = multi_hs;
    hs.sort_by(|a, b| a.total_cmp(b));
    let med_h = hs[hs.len() / 2].max(1.0);
    let top_line = lines
        .iter()
        .filter(|l| l.text.trim().chars().count() >= 2)
        .min_by(|a, b| a.bbox.y.total_cmp(&b.bbox.y).then_with(|| a.bbox.x.total_cmp(&b.bbox.x)))?;
    Some((med_h, top_line.bbox))
}

fn find_drop_cap_target_bucket(
    dc: RectF,
    buckets: &[(&LayoutCandidate, Vec<OcrLine>)],
    skip_idx: Option<usize>,
    min_height_ratio: f32,
) -> Option<usize> {
    let mut best: Option<(usize, f32)> = None;
    for (i, (cand, rlines)) in buckets.iter().enumerate() {
        if skip_idx == Some(i) || !is_body_leaf_kind(&cand.kind) {
            continue;
        }
        let Some((med_h, top_bbox)) = bucket_body_metrics(rlines) else {
            continue;
        };
        if dc.h < med_h * min_height_ratio {
            continue;
        }
        let gap_x = top_bbox.x - dc.right();
        let dy_top = (dc.y - top_bbox.y).abs();
        if gap_x < -med_h * 0.6 || gap_x > med_h * 1.5 {
            continue;
        }
        if dy_top > med_h * 1.2 || dc.bottom() < top_bbox.y + med_h * 0.5 || dc.y > top_bbox.bottom() {
            continue;
        }
        let dist = gap_x.max(0.0) + dy_top;
        if best.is_none_or(|(_, bd)| dist < bd) {
            best = Some((i, dist));
        }
    }
    best.map(|(i, _)| i)
}

fn union_rect(a: RectF, b: RectF) -> RectF {
    let x = a.x.min(b.x);
    let y = a.y.min(b.y);
    RectF {
        x,
        y,
        w: a.right().max(b.right()) - x,
        h: a.bottom().max(b.bottom()) - y,
    }
}

/// Clusters unassigned lines by local proximity so opposite-corner unassigned lines
/// never fuse into a single page-spanning bbox that blocks XY-Cut.
fn cluster_unassigned_lines(lines: Vec<OcrLine>) -> Vec<Vec<OcrLine>> {
    if lines.len() <= 1 {
        return if lines.is_empty() { vec![] } else { vec![lines] };
    }
    let mut hs: Vec<f32> = lines.iter().map(|l| l.bbox.h.max(1.0)).collect();
    hs.sort_by(|a, b| a.total_cmp(b));
    let med_h = hs[hs.len() / 2];
    let tol_x = (med_h * 2.5).max(36.0);
    let tol_y = (med_h * 2.0).max(28.0);
    let n = lines.len();
    let mut visited = vec![false; n];
    let mut groups = Vec::new();
    for start in 0..n {
        if visited[start] {
            continue;
        }
        visited[start] = true;
        let mut stack = vec![start];
        let mut group = Vec::new();
        while let Some(u) = stack.pop() {
            group.push(lines[u].clone());
            let a = lines[u].bbox;
            for v in 0..n {
                if visited[v] {
                    continue;
                }
                let b = lines[v].bbox;
                let gx = (b.x - a.right()).max(a.x - b.right()).max(0.0);
                let gy = (b.y - a.bottom()).max(a.y - b.bottom()).max(0.0);
                if gx <= tol_x && gy <= tol_y {
                    visited[v] = true;
                    stack.push(v);
                }
            }
        }
        groups.push(group);
    }
    groups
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
    let mut leaf_assigned = 0usize;
    let mut total_assigned = 0usize;
    let mut unassigned = Vec::new();
    for line in lines {
        // Prefer compact leaf text boxes over enclosing container boxes (e.g. `table`).
        let pick = |leaf_only: bool| {
            buckets
                .iter()
                .enumerate()
                .filter(|(_, (c, _))| !leaf_only || is_leaf_text_kind(&c.kind))
                .map(|(i, (c, _))| (i, overlap_ratio(line.bbox, c.bbox), (c.bbox.w * c.bbox.h).max(1.0), c.score))
                .filter(|&(_, ratio, _, _)| ratio >= 0.50)
                .max_by(|a, b| {
                    // Within 0.15 coverage, prefer tighter (smaller area) box to avoid
                    // wide cross-column boxes absorbing neighboring column lines.
                    if (a.1 - b.1).abs() <= 0.15 {
                        b.2.total_cmp(&a.2).then_with(|| a.3.total_cmp(&b.3))
                    } else {
                        a.1.total_cmp(&b.1)
                    }
                })
                .map(|(i, _, _, _)| i)
        };
        if let Some(idx) = pick(true) {
            buckets[idx].1.push(line.clone());
            leaf_assigned += 1;
            total_assigned += 1;
        } else if let Some(idx) = pick(false) {
            buckets[idx].1.push(line.clone());
            total_assigned += 1;
        } else {
            unassigned.push(line.clone());
        }
    }
    let leaf_cnt = candidates.iter().filter(|c| is_leaf_text_kind(&c.kind)).count();
    let container_cnt = candidates.len() - leaf_cnt;
    eprintln!(
        "[scano-ocr] layout=ok elements={} (leaf={} container={}) leaf_assigned={}/{} total_assigned={} unassigned={}",
        candidates.len(),
        leaf_cnt,
        container_cnt,
        leaf_assigned,
        lines.len(),
        total_assigned,
        unassigned.len()
    );
    // Require LEAF text regions (excluding containers like `table`) to cover at least
    // 70% of detected lines; otherwise fall back to geometric clustering.
    if leaf_assigned * 10 < lines.len() * 7 {
        return Vec::new();
    }
    // Re-attach isolated oversized drop-cap initials from `unassigned` into their
    // adjacent multi-line body text bucket so DocLayout never splits them apart.
    let mut still_unassigned = Vec::with_capacity(unassigned.len());
    for line in unassigned {
        if is_drop_cap_candidate_line(&line)
            && let Some(target_idx) = find_drop_cap_target_bucket(line.bbox, &buckets, None, 1.45)
        {
            buckets[target_idx].1.push(line);
        } else {
            still_unassigned.push(line);
        }
    }
    // Also merge standalone 1-char tall drop-cap buckets into adjacent body buckets.
    let mut moves: Vec<(usize, usize)> = Vec::new();
    for (i, (_, rlines)) in buckets.iter().enumerate() {
        if rlines.len() == 1 && is_drop_cap_candidate_line(&rlines[0]) {
            if let Some(target_idx) =
                find_drop_cap_target_bucket(rlines[0].bbox, &buckets, Some(i), 1.55)
            {
                moves.push((i, target_idx));
            }
        }
    }
    for (src, dst) in moves {
        if src == dst || buckets[src].1.len() != 1 {
            continue;
        }
        let dc_line = buckets[src].1.pop().unwrap();
        buckets[dst].1.push(dc_line);
    }

    // Re-attach isolated continuation lines from `still_unassigned` that sit tightly
    // above or below a `text` bucket (e.g. PP-DocLayout-M clipping line 1 `【Label】...,`
    // off the top of a 5-line bullet paragraph or clipping the final tail line off the bottom).
    let still_unassigned = reattach_unassigned_continuation_lines(still_unassigned, &mut buckets);

    let mut regions: Vec<OcrRegionResult> = Vec::new();
    for (cand, mut rlines) in buckets {
        if rlines.is_empty() {
            continue;
        }
        sort_ocr_lines_reading_order(&mut rlines);
        let bbox = rlines
            .iter()
            .map(|l| l.bbox)
            .fold(cand.bbox, union_rect);
        let source_text = join_ocr_lines(&rlines);
        regions.push(OcrRegionResult {
            bbox,
            source_text,
            translated_text: None,
            lines: rlines,
            line_height: None,
            layout_kind: Some(cand.kind.clone()),
            layout_score: Some(cand.score),
        });
    }
    // Group continuous uncovered lines locally so distant uncovered lines never form
    // a page-spanning bbox that breaks XY-Cut reading order.
    for mut group in cluster_unassigned_lines(still_unassigned) {
        sort_ocr_lines_reading_order(&mut group);
        let bbox = group
            .iter()
            .map(|l| l.bbox)
            .reduce(union_rect)
            .unwrap_or_default();
        let source_text = join_ocr_lines(&group);
        regions.push(OcrRegionResult {
            bbox,
            source_text,
            translated_text: None,
            lines: group,
            line_height: None,
            layout_kind: Some("unassigned".into()),
            layout_score: None,
        });
    }
    sort_regions_reading_order(&mut regions);
    regions
}

/// Re-attaches uncovered lines that belong directly above or below an adjacent `text`
/// bucket at normal intra-paragraph line spacing (prevents DocLayout clipping the first
/// `【Label】...,` line or final tail line into a separate orphan `unassigned` region).
fn reattach_unassigned_continuation_lines(
    unassigned: Vec<OcrLine>,
    buckets: &mut [(&LayoutCandidate, Vec<OcrLine>)],
) -> Vec<OcrLine> {
    let mut remaining = Vec::new();
    for line in unassigned {
        if line.text.trim().is_empty() {
            continue;
        }
        let mut best: Option<(f32, usize)> = None;
        for (idx, (cand, rlines)) in buckets.iter().enumerate() {
            if cand.kind != "text" || rlines.is_empty() {
                continue;
            }
            let mut sorted = rlines.clone();
            sort_ocr_lines_reading_order(&mut sorted);
            let top = &sorted[0];
            let bot = &sorted[sorted.len() - 1];
            let med_h = sorted.iter().map(|l| l.bbox.h).fold(0.0_f32, f32::max).max(6.0);
            let mut intra_gaps: Vec<f32> = sorted
                .windows(2)
                .map(|w| (w[1].bbox.y - w[0].bbox.bottom()).max(0.0))
                .collect();
            intra_gaps.sort_by(f32::total_cmp);
            let intra_gap = if intra_gaps.is_empty() {
                med_h * 0.65
            } else {
                intra_gaps[intra_gaps.len() / 2].max(med_h * 0.35)
            };
            let max_gap = intra_gap * 1.45 + 3.0;
            let ov_x = (line.bbox.right().min(top.bbox.right()) - line.bbox.x.max(top.bbox.x))
                .max(line.bbox.right().min(bot.bbox.right()) - line.bbox.x.max(bot.bbox.x));
            let min_w = line.bbox.w.min(top.bbox.w.max(bot.bbox.w)).max(1.0);
            if ov_x < 0.35 * min_w {
                continue;
            }

            // Case 1: directly above the top line of a `text` bucket.
            let above_gap = top.bbox.y - line.bbox.bottom();
            let h_ref_top = (line.bbox.h + top.bbox.h) * 0.5;
            let above_ok = above_gap >= -0.25 * h_ref_top
                && above_gap <= max_gap
                && (line.bbox.h - top.bbox.h).abs() <= 0.40 * h_ref_top
                && (line.bbox.x - top.bbox.x).abs() <= 1.25 * h_ref_top
                && (line_continues_into(&line.text, &top.text)
                    || (starts_with_bracket_label(&line.text) && !starts_with_bracket_label(&top.text)));
            if above_ok {
                let score = above_gap.abs();
                if best.is_none_or(|(bs, _)| score < bs) {
                    best = Some((score, idx));
                }
                continue;
            }

            // Case 2: directly below the bottom line of a `text` bucket.
            let below_gap = line.bbox.y - bot.bbox.bottom();
            let h_ref_bot = (line.bbox.h + bot.bbox.h) * 0.5;
            let below_ok = below_gap >= -0.25 * h_ref_bot
                && below_gap <= max_gap
                && (line.bbox.h - bot.bbox.h).abs() <= 0.40 * h_ref_bot
                && (line.bbox.x - bot.bbox.x).abs() <= 1.25 * h_ref_bot
                && line_continues_into(&bot.text, &line.text);
            if below_ok {
                let score = below_gap.abs();
                if best.is_none_or(|(bs, _)| score < bs) {
                    best = Some((score, idx));
                }
            }
        }
        if let Some((_, idx)) = best {
            buckets[idx].1.push(line);
        } else {
            remaining.push(line);
        }
    }
    remaining
}

fn starts_with_bracket_label(text: &str) -> bool {
    let t = text.trim_start();
    matches!(t.chars().next(), Some('【' | '[' | '•' | '·' | '●' | '▪' | '■'))
}

fn line_continues_into(prev: &str, next: &str) -> bool {
    let p = prev.trim_end();
    let n = next.trim_start();
    if p.is_empty() || n.is_empty() {
        return false;
    }
    if starts_with_bracket_label(n) {
        return false;
    }
    let last = p.chars().last().unwrap();
    if matches!(last, ',' | '，' | '、' | ';' | '；' | ':' | '：' | '-' | '–' | '—') {
        return true;
    }
    let ends_terminal = matches!(last, '.' | '。' | '!' | '！' | '?' | '？');
    let next_lower = n.chars().next().is_some_and(|c| c.is_ascii_lowercase());
    !ends_terminal && next_lower
}

fn is_no_space_ocr_char(c: char) -> bool {
    matches!(
        c as u32,
        0x4E00..=0x9FFF
            | 0x3400..=0x4DBF
            | 0xF900..=0xFAFF
            | 0x20000..=0x2EBEF
            | 0x3040..=0x30FF
            | 0x31F0..=0x31FF
            | 0xFF66..=0xFF9F
            | 0x0E00..=0x0EFF
            | 0x1000..=0x109F
            | 0x1780..=0x17FF
    )
}

fn is_cjk_punct(c: char) -> bool {
    matches!(
        c,
        '，' | '。' | '！' | '？' | '；' | '：' | '、' | '”' | '“' | '）' | '（' | '】' | '【'
            | '》' | '《' | '」' | '「' | '』' | '『' | '—' | '…' | '·' | '・' | '～' | '〜'
    )
}

fn is_no_space_before_char(c: char) -> bool {
    matches!(
        c,
        ',' | '.' | '!' | '?' | ';' | ':' | ')' | ']' | '}' | '%' | '،' | '؛' | '؟'
            | '，' | '。' | '！' | '？' | '；' | '：' | '、' | '）' | '】' | '》' | '」' | '』'
    )
}

fn is_no_space_after_char(c: char) -> bool {
    matches!(c, '(' | '[' | '{' | '（' | '【' | '《' | '「' | '『' | '“' | '‘')
}

fn is_compound_hyphen_prefix(prefix_lower: &str) -> bool {
    matches!(
        prefix_lower,
        "well"
            | "self"
            | "non"
            | "co"
            | "ex"
            | "all"
            | "half"
            | "high"
            | "low"
            | "long"
            | "short"
            | "full"
            | "part"
            | "real"
            | "open"
            | "cross"
            | "up"
            | "e"
            | "t"
            | "u"
            | "x"
    )
}

fn join_ocr_lines(lines: &[OcrLine]) -> String {
    let mut out = String::new();
    for line in lines {
        let seg = line.text.trim();
        if seg.is_empty() {
            continue;
        }
        if !out.is_empty() {
            let next_first = seg.chars().next();
            let last = out.chars().last();
            // Soft hyphen at end of line always joins directly without the hyphen.
            if last == Some('\u{00AD}') {
                out.pop();
                out.push_str(seg);
                continue;
            }
            // Hard hyphen line break: `inter-\nnational` -> `international`,
            // while preserving compounds (`well-known`, `self-driving`, `E-Mail`, `10-20`).
            if matches!(last, Some('-' | '\u{2010}' | '\u{2011}'))
                && let Some(nc) = next_first
            {
                let before_hyphen = out[..out.len() - last.unwrap().len_utf8()].chars().last();
                if before_hyphen.is_some_and(|c| c.is_ascii_digit()) && nc.is_ascii_digit() {
                    out.push_str(seg);
                    continue;
                }
                if before_hyphen.is_some_and(|c| c.is_alphabetic() && !is_no_space_ocr_char(c))
                    && nc.is_alphabetic()
                    && !is_no_space_ocr_char(nc)
                {
                    let without_h = &out[..out.len() - last.unwrap().len_utf8()];
                    let prev_word = without_h
                        .rsplit(|c: char| !c.is_alphabetic())
                        .next()
                        .unwrap_or("");
                    let keep_hyphen = nc.is_uppercase()
                        || prev_word.chars().count() <= 1
                        || is_compound_hyphen_prefix(&prev_word.to_ascii_lowercase());
                    if !keep_hyphen {
                        out.pop();
                    }
                    out.push_str(seg);
                    continue;
                }
            }
            // French/Italian/English apostrophe elision: `l’\néconomie` -> `l’économie`.
            if matches!(last, Some('\'' | '\u{2019}'))
                && let Some(nc) = next_first
            {
                let before_ap = out[..out.len() - last.unwrap().len_utf8()].chars().last();
                if before_ap.is_some_and(|c| c.is_alphabetic() && !is_no_space_ocr_char(c))
                    && nc.is_alphabetic()
                    && !is_no_space_ocr_char(nc)
                {
                    out.push_str(seg);
                    continue;
                }
            }
            let no_space = match (last, next_first) {
                (Some(l), Some(n)) => {
                    is_no_space_after_char(l)
                        || is_no_space_before_char(n)
                        || is_cjk_punct(l)
                        || is_cjk_punct(n)
                        || (is_no_space_ocr_char(l) && is_no_space_ocr_char(n))
                }
                _ => false,
            };
            if !no_space {
                out.push(' ');
            }
        }
        out.push_str(seg);
    }
    out
}

/// Selects the top-most 4–6 lines by vertical reading order for priority
/// first-batch recognition when a long screenshot has >= 10 lines.
/// Running without waiting for CPU layout lets GPU DET -> REC start immediately.
fn select_priority_indices(boxes: &[RectF]) -> Option<Vec<usize>> {
    if boxes.len() < 10 {
        return None;
    }
    let mut order: Vec<usize> = (0..boxes.len()).collect();
    order.sort_by(|&a, &b| {
        boxes[a]
            .y
            .total_cmp(&boxes[b].y)
            .then(boxes[a].x.total_cmp(&boxes[b].x))
    });
    // Include up to 5 top lines, stopping early if there is a clear paragraph gap
    // after at least 3 lines so we don't split a paragraph mid-sentence.
    let mut chosen = Vec::with_capacity(6);
    for (pos, &idx) in order.iter().enumerate() {
        if pos >= 3 {
            let prev = boxes[order[pos - 1]];
            let cur = boxes[idx];
            let gap = cur.y - prev.bottom();
            let line_h = prev.h.max(cur.h).max(1.0);
            if gap > line_h * 0.65 || chosen.len() >= 6 {
                break;
            }
        }
        chosen.push(idx);
    }
    if chosen.len() < 2 || boxes.len().saturating_sub(chosen.len()) < 4 {
        return None;
    }
    chosen.sort_unstable();
    Some(chosen)
}

fn predict_rgb(loaded: &LoadedLocalOcr, rgb: image::RgbImage) -> Result<OcrOutput, OcrError> {
    predict_rgb_with_stream(loaded, rgb, None)
}

fn predict_rgb_with_stream(
    loaded: &LoadedLocalOcr,
    rgb: image::RgbImage,
    mut on_partial: Option<&mut dyn FnMut(OcrOutput)>,
) -> Result<OcrOutput, OcrError> {
    let mut out = OcrOutput {
        provider_id: "local-oar".into(),
        ..Default::default()
    };
    let t0 = std::time::Instant::now();

    // Run PP-DocLayout-M (CPU) concurrently across BOTH DET and REC (GPU) so
    // GPU recognition starts immediately after DET without stalling for CPU layout.
    let (det_ms, rec_ms, layout_ms, lines, layout_candidates) = std::thread::scope(|s| -> Result<_, OcrError> {
        let layout_handle = loaded.layout.as_ref().map(|layout_pred| {
            let rgb_for_layout = rgb.clone();
            s.spawn(move || {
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
            })
        });

        let td = std::time::Instant::now();
        let det_res = loaded.det.predict_refs(&[&rgb]);
        let det_ms = td.elapsed().as_millis();

        let detections = det_res
            .map_err(provider)?
            .detections
            .into_iter()
            .next()
            .unwrap_or_default();

        if detections.is_empty() {
            let (cands, layout_ms) = layout_handle
                .and_then(|h| h.join().ok())
                .unwrap_or_default();
            return Ok((det_ms, 0u128, layout_ms, Vec::new(), cands));
        }

        // Perspective-corrected crops from the lossless RGB source image.
        let bboxes: Vec<BoundingBox> = detections.into_iter().map(|d| d.bbox).collect();
        let cropped = BBoxCrop::batch_crop_rotated_bounding_boxes(&rgb, &bboxes);
        let mut valid_rects = Vec::with_capacity(bboxes.len());
        let mut valid_crops = Vec::with_capacity(bboxes.len());
        for (bbox, crop_res) in bboxes.iter().zip(cropped) {
            if let Ok(crop) = crop_res {
                valid_rects.push(rect(bbox));
                valid_crops.push(crop);
            }
        }

        if valid_crops.is_empty() {
            let (cands, layout_ms) = layout_handle
                .and_then(|h| h.join().ok())
                .unwrap_or_default();
            return Ok((det_ms, 0u128, layout_ms, Vec::new(), cands));
        }

        // Ladder-bucketed GPU-ArgMax recognition (with optional priority first batch).
        let tr = std::time::Instant::now();
        let mut recognized: Vec<(String, f32)> = vec![(String::new(), 0.0); valid_crops.len()];
        if let (Some(cb), Some(priority)) = (
            on_partial.as_mut(),
            select_priority_indices(&valid_rects),
        ) {
            let mut is_priority = vec![false; valid_crops.len()];
            let first_crops: Vec<&image::RgbImage> = priority
                .iter()
                .map(|&i| {
                    is_priority[i] = true;
                    &valid_crops[i]
                })
                .collect();
            let first_res = loaded.rec.recognize_crops(&first_crops)?;
            let mut partial_lines = Vec::with_capacity(priority.len());
            for (&idx, (text, score)) in priority.iter().zip(first_res) {
                if !text.trim().is_empty() {
                    partial_lines.push(OcrLine {
                        bbox: valid_rects[idx],
                        text: text.clone(),
                        confidence: score,
                    });
                }
                recognized[idx] = (text, score);
            }
            if !partial_lines.is_empty() {
                cb(OcrOutput {
                    provider_id: "local-oar".into(),
                    lines: partial_lines,
                    ..Default::default()
                });
            }

            let rest_indices: Vec<usize> = (0..valid_crops.len())
                .filter(|&i| !is_priority[i])
                .collect();
            let rest_crops: Vec<&image::RgbImage> =
                rest_indices.iter().map(|&i| &valid_crops[i]).collect();
            let rest_res = loaded.rec.recognize_crops(&rest_crops)?;
            for (idx, item) in rest_indices.into_iter().zip(rest_res) {
                recognized[idx] = item;
            }
        } else {
            let all_refs: Vec<&image::RgbImage> = valid_crops.iter().collect();
            recognized = loaded.rec.recognize_crops(&all_refs)?;
        }
        let rec_ms = tr.elapsed().as_millis();

        let mut lines = Vec::with_capacity(valid_rects.len());
        let mut empty_or_punct = 0usize;
        let total_det = valid_rects.len();
        for (bbox, (text, confidence)) in valid_rects.into_iter().zip(recognized) {
            let trimmed = text.trim();
            let has_alnum_or_cjk = trimmed.chars().any(|c| c.is_alphanumeric());
            if trimmed.is_empty() || (!has_alnum_or_cjk && confidence < 0.70) {
                empty_or_punct += 1;
            }
            if !trimmed.is_empty() {
                lines.push(OcrLine {
                    bbox,
                    text,
                    confidence,
                });
            }
        }
        if total_det >= 4 && empty_or_punct * 2 >= total_det {
            eprintln!(
                "[scano-ocr] unsupported_script_warning: {empty_or_punct}/{total_det} detected boxes returned empty or punctuation-only text (local PP-OCRv6 Small does not support Korean Hangul, Cyrillic, or Arabic)"
            );
        }
        let (cands, layout_ms) = layout_handle
            .and_then(|h| h.join().ok())
            .unwrap_or_default();
        Ok((det_ms, rec_ms, layout_ms, lines, cands))
    })?;

    out.lines = lines;
    if !layout_candidates.is_empty() {
        out.regions = build_layout_regions(&out.lines, &layout_candidates);
    }
    eprintln!(
        "[scano-ocr] stages: det={det_ms}ms rec={rec_ms}ms layout={layout_ms}ms total={}ms lines={} regions={} gpu_argmax={}",
        t0.elapsed().as_millis(),
        out.lines.len(),
        out.regions.len(),
        loaded.rec.gpu_argmax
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
const MIRROR_UA: &str = "pip/24.0";
const ORT_VERSION: &str = "1.24.4";
#[cfg(windows)]
const ORT_DIRECTML_VERSION: &str = "1.24.4";

#[cfg(target_os = "linux")]
fn webgpu_wheel_urls() -> Vec<String> {
    let rel = match std::env::consts::ARCH {
        "x86_64" => "packages/98/57/656e7b4071d754674fc9f749bcd9dc0229efc685b084ca71932a34d7cad4/onnxruntime_ep_webgpu-0.6.0-py3-none-manylinux_2_28_x86_64.whl",
        "aarch64" => "packages/0b/03/9386f307447c5805774f8a870bd1eb0e853db0848a3213d419e17f6f113c/onnxruntime_ep_webgpu-0.6.0-py3-none-manylinux_2_28_aarch64.whl",
        _ => return Vec::new(),
    };
    vec![
        format!("https://mirrors.aliyun.com/pypi/{rel}"),
        format!("https://pypi.tuna.tsinghua.edu.cn/{rel}"),
        format!("https://files.pythonhosted.org/{rel}"),
    ]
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

#[cfg(not(windows))]
fn runtime_download_sources(package: &str) -> Vec<(String, String)> {
    let mut sources = Vec::new();
    let wheel_rel = match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => Some("packages/6d/ab/5b68110e0460d73fad814d5bd11c7b1ddcce5c37b10177eb264d6a36e331/onnxruntime-1.24.4-cp312-cp312-manylinux_2_27_x86_64.manylinux_2_28_x86_64.whl"),
        ("linux", "aarch64") => Some("packages/aa/60/c4d1c8043eb42f8a9aa9e931c8c293d289c48ff463267130eca97d13357f/onnxruntime-1.24.4-cp312-cp312-manylinux_2_27_aarch64.manylinux_2_28_aarch64.whl"),
        _ => None,
    };
    if let Some(rel) = wheel_rel {
        sources.push((format!("https://mirrors.aliyun.com/pypi/{rel}"), "runtime.whl".into()));
        sources.push((format!("https://pypi.tuna.tsinghua.edu.cn/{rel}"), "runtime.whl".into()));
    }
    sources.push((
        format!("https://github.com/microsoft/onnxruntime/releases/download/v{ORT_VERSION}/{package}.tgz"),
        package.to_owned(),
    ));
    sources
}

#[cfg(windows)]
fn runtime_package() -> Result<String, OcrError> {
    let rid = match std::env::consts::ARCH {
        "x86_64" => "win-x64",
        "aarch64" => "win-arm64",
        _ => return Err(provider("当前架构不支持自动下载 DirectML ONNX Runtime")),
    };
    Ok(format!("runtimes/{rid}/native/{LIB}"))
}

#[cfg(windows)]
fn runtime_download_sources(package: &str) -> Vec<(String, String)> {
    let rel = format!(
        "microsoft.ml.onnxruntime.directml/{ORT_DIRECTML_VERSION}/microsoft.ml.onnxruntime.directml.{ORT_DIRECTML_VERSION}.nupkg"
    );
    vec![
        (
            format!("https://mirrors.huaweicloud.com/repository/nuget/v3/{rel}"),
            package.to_owned(),
        ),
        (
            format!("https://api.nuget.org/v3-flatcontainer/{rel}"),
            package.to_owned(),
        ),
    ]
}

#[cfg(not(windows))]
fn extract_runtime(data: &[u8], package: &str, out: &mut fs::File) -> io::Result<()> {
    if package.ends_with(".whl") {
        let mut archive = zip::ZipArchive::new(io::Cursor::new(data))
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
        let is_webgpu = package == "webgpu.whl";
        for i in 0..archive.len() {
            let mut entry = archive
                .by_index(i)
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
            let name = entry.name().replace('\\', "/");
            let base = name.rsplit('/').next().unwrap_or("");
            let matched = if is_webgpu {
                base == WEBGPU_LIB
            } else {
                base == LIB || base.starts_with("libonnxruntime.so.")
            };
            if matched {
                io::copy(&mut entry, out)?;
                return Ok(());
            }
        }
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            if is_webgpu {
                "missing libonnxruntime_providers_webgpu.so in wheel"
            } else {
                "missing libonnxruntime.so in wheel"
            },
        ));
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

#[cfg(any(windows, test))]
fn extract_zip_exact_entry(data: &[u8], target_entry: &str, out: &mut impl io::Write) -> io::Result<()> {
    let mut archive = zip::ZipArchive::new(io::Cursor::new(data))
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
        let name = entry.name().replace('\\', "/");
        if name.eq_ignore_ascii_case(target_entry) {
            io::copy(&mut entry, out)?;
            return Ok(());
        }
    }
    Err(io::Error::new(
        io::ErrorKind::InvalidData,
        format!("missing {target_entry} in archive"),
    ))
}

#[cfg(windows)]
fn extract_runtime(data: &[u8], target_entry: &str, out: &mut fs::File) -> io::Result<()> {
    extract_zip_exact_entry(data, target_entry, out)
}

const ARGMAX_CACHE_FILES: [&str; 4] = [
    "rec.argmax.v1.onnx",
    "rec.argmax.v1.meta",
    "rec.argmax.v2.onnx",
    "rec.argmax.v2.meta",
];

fn cleanup_old_files(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.contains(".old.") || name.ends_with(".old") {
            let _ = fs::remove_file(entry.path());
        }
    }
}

fn move_locked_aside(target: &Path) -> io::Result<PathBuf> {
    let name = target
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("asset");
    let pid = std::process::id();
    for attempt in 0..8u32 {
        let suffix = if attempt == 0 {
            format!("{name}.old.{pid}")
        } else {
            format!("{name}.old.{pid}.{attempt}")
        };
        let backup = target.with_file_name(suffix);
        let _ = fs::remove_file(&backup);
        match fs::rename(target, &backup) {
            Ok(()) => return Ok(backup),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::PermissionDenied,
        "unable to rename locked asset aside",
    ))
}

fn replace_file(part: &Path, target: &Path) -> io::Result<()> {
    match fs::rename(part, target) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied && target.exists() => {
            // On Windows, overwriting a loaded DLL (e.g. onnxruntime.dll) fails with
            // ERROR_ACCESS_DENIED (os error 5), whereas renaming the in-use DLL aside
            // and moving the replacement into place succeeds atomically.
            let backup = move_locked_aside(target)?;
            if let Err(rename_err) = fs::rename(part, target) {
                let _ = fs::rename(&backup, target);
                return Err(rename_err);
            }
            let _ = fs::remove_file(&backup);
            Ok(())
        }
        Err(e) => Err(e),
    }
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
    })().and_then(|()| replace_file(&part, &dir.join(name)));
    if result.is_err() {
        let _ = fs::remove_file(part);
    }
    result
}

async fn fetch_first_ok(
    client: &reqwest::Client,
    sources: &[(String, String)],
    ua: &str,
) -> Result<(Vec<u8>, String), OcrError> {
    let mut last_err = None;
    for (url, tag) in sources {
        match client
            .get(url)
            .header(reqwest::header::USER_AGENT, ua)
            .send()
            .await
            .and_then(|r| r.error_for_status())
        {
            Ok(resp) => match resp.bytes().await {
                Ok(data) if !data.is_empty() => return Ok((data.to_vec(), tag.clone())),
                Ok(_) => last_err = Some(provider(format!("empty response from {url}"))),
                Err(e) => last_err = Some(e.into()),
            },
            Err(e) => {
                eprintln!("[scano-ocr] mirror {url} failed ({e}), trying next...");
                last_err = Some(e.into());
            }
        }
    }
    Err(last_err.unwrap_or_else(|| provider("no download mirror available")))
}

pub async fn download_local_ocr_assets(dir: &Path) -> Result<LocalOcrStatus, OcrError> {
    let package = runtime_package()?;
    tokio::fs::create_dir_all(dir).await.map_err(provider)?;
    cleanup_old_files(dir);
    let client = crate::apply_proxy(
        reqwest::Client::builder()
            .user_agent(DOWNLOAD_UA)
            .timeout(Duration::from_secs(300)),
    )
    .build()?;
    for (name, file_path) in [
        (FILES[0], "pp-ocrv6_small_det.onnx"),
        (FILES[1], "pp-ocrv6_small_rec.onnx"),
        (FILES[2], "ppocrv6_dict.txt"),
    ] {
        let url = format!("{MODELS_V6}{file_path}");
        let data = client.get(url).send().await?.error_for_status()?.bytes().await?;
        let dest = dir.to_owned();
        tokio::task::spawn_blocking(move || install(&dest, name, &data, None))
            .await
            .map_err(provider)?
            .map_err(provider)?;
    }
    // Download ONNX Runtime library from CN mirrors first, falling back to upstream.
    let rt_sources = runtime_download_sources(&package);
    let (rt_data, rt_pkg) = fetch_first_ok(&client, &rt_sources, MIRROR_UA).await?;
    let dest = dir.to_owned();
    tokio::task::spawn_blocking(move || install(&dest, LIB, &rt_data, Some(&rt_pkg)))
        .await
        .map_err(provider)?
        .map_err(provider)?;

    #[cfg(target_os = "linux")]
    {
        let webgpu_sources: Vec<(String, String)> = webgpu_wheel_urls()
            .into_iter()
            .map(|u| (u, "webgpu.whl".into()))
            .collect();
        if !webgpu_sources.is_empty() {
            match fetch_first_ok(&client, &webgpu_sources, MIRROR_UA).await {
                Ok((data, pkg)) => {
                    let dest = dir.to_owned();
                    let res = tokio::task::spawn_blocking(move || {
                        install(&dest, WEBGPU_LIB, &data, Some(&pkg))
                    })
                    .await;
                    if let Err(e) = res.map_err(provider).and_then(|r| r.map_err(provider)) {
                        eprintln!("[scano-ocr] optional WebGPU EP install failed: {e}");
                    }
                }
                Err(e) => eprintln!("[scano-ocr] optional WebGPU EP download failed: {e}"),
            }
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
    for cache in ARGMAX_CACHE_FILES {
        let _ = fs::remove_file(dir.join(cache));
    }
    let _ = tokio::fs::write(dir.join(VERSION_FILE), PPOCRV6_TAG).await;
    Ok(inspect_local_ocr(dir))
}

pub fn clear_local_ocr_assets(dir: &Path) -> io::Result<()> {
    cleanup_old_files(dir);
    for name in FILES
        .into_iter()
        .chain([VERSION_FILE, WEBGPU_LIB, LAYOUT_MODEL])
        .chain(ARGMAX_CACHE_FILES)
    {
        for path in [dir.join(name), dir.join(format!("{name}.part"))] {
            match fs::remove_file(&path) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) if e.kind() == io::ErrorKind::PermissionDenied && path.exists() => {
                    // On Windows a loaded onnxruntime.dll cannot be unlinked in-place;
                    // rename it aside so the model directory is immediately clean.
                    let _ = move_locked_aside(&path)?;
                }
                Err(e) => return Err(e),
                Ok(()) => {}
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
        assert!(s.needs_update, "missing version.txt and layout.onnx should flag needs_update");
        assert_eq!(s.total_bytes, 12);
        assert_eq!(s.dylib_path, Some(dir.join(LIB)));
        fs::write(dir.join(VERSION_FILE), PPOCRV6_TAG).unwrap();
        assert!(inspect_local_ocr(&dir).needs_update, "missing layout.onnx should still flag needs_update");
        install(&dir, LAYOUT_MODEL, b"lay", None).unwrap();
        if cfg!(windows) {
            // Non-PE dummy DLL should trigger arch mismatch update; valid host PE header clears it.
            assert!(inspect_local_ocr(&dir).needs_update);
            let mut pe = vec![0u8; 0x80];
            pe[0..2].copy_from_slice(b"MZ");
            pe[0x3C..0x40].copy_from_slice(&(0x40u32).to_le_bytes());
            pe[0x40..0x44].copy_from_slice(b"PE\0\0");
            let machine = expected_pe_machine(std::env::consts::ARCH).unwrap_or(0x8664);
            pe[0x44..0x46].copy_from_slice(&machine.to_le_bytes());
            install(&dir, LIB, &pe, None).unwrap();
        }
        assert!(!inspect_local_ocr(&dir).needs_update);
        fs::write(dir.join(format!("{LIB}.old.1234")), b"stale").unwrap();
        cleanup_old_files(&dir);
        assert!(!dir.join(format!("{LIB}.old.1234")).exists());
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

    #[test]
    fn windows_nupkg_extracts_exact_arch_not_first_arm64() {
        use std::io::Write;
        let mut buf = io::Cursor::new(Vec::new());
        {
            let mut zw = zip::ZipWriter::new(&mut buf);
            let opts = zip::write::SimpleFileOptions::default();
            zw.start_file("runtimes/win-arm64/native/onnxruntime.dll", opts).unwrap();
            zw.write_all(b"ARM64_DLL").unwrap();
            zw.start_file("runtimes/win-x64/native/onnxruntime.dll", opts).unwrap();
            zw.write_all(b"X64_DLL").unwrap();
            zw.finish().unwrap();
        }
        let mut out = Vec::new();
        extract_zip_exact_entry(
            buf.get_ref(),
            "runtimes/win-x64/native/onnxruntime.dll",
            &mut out,
        )
        .unwrap();
        assert_eq!(out, b"X64_DLL");
    }

    #[test]
    fn pe_machine_header_detects_arch() {
        let mut pe = vec![0u8; 0x80];
        pe[0..2].copy_from_slice(b"MZ");
        pe[0x3C..0x40].copy_from_slice(&(0x40u32).to_le_bytes());
        pe[0x40..0x44].copy_from_slice(b"PE\0\0");
        pe[0x44..0x46].copy_from_slice(&0x8664u16.to_le_bytes());
        assert_eq!(pe_machine_from_bytes(&pe), Some(0x8664));
        pe[0x44..0x46].copy_from_slice(&0xAA64u16.to_le_bytes());
        assert_eq!(pe_machine_from_bytes(&pe), Some(0xAA64));
    }

    fn make_region(label: &str, x: f32, y: f32, w: f32, h: f32) -> OcrRegionResult {
        OcrRegionResult {
            bbox: RectF { x, y, w, h },
            source_text: label.into(),
            translated_text: None,
            lines: Vec::new(),
            line_height: None,
            layout_kind: Some("text".into()),
            layout_score: Some(0.9),
        }
    }

    fn make_line(text: &str, x: f32, y: f32, w: f32, h: f32) -> OcrLine {
        OcrLine {
            bbox: RectF { x, y, w, h },
            text: text.into(),
            confidence: 0.99,
        }
    }

    #[test]
    fn xy_cut_banner_three_cols_and_single_region_col() {
        // Full-width title + 3 columns where col2 has only ONE tall region, plus aligned row gaps.
        let mut regions = vec![
            make_region("c3p2", 420., 160., 180., 80.),
            make_region("c1p1", 0., 60., 180., 80.),
            make_region("footer", 0., 260., 600., 30.),
            make_region("c2p1", 210., 60., 180., 180.),
            make_region("title", 0., 0., 600., 40.),
            make_region("c3p1", 420., 60., 180., 80.),
            make_region("c1p2", 0., 160., 180., 80.),
        ];
        sort_regions_reading_order(&mut regions);
        let order: Vec<&str> = regions.iter().map(|r| r.source_text.as_str()).collect();
        assert_eq!(
            order,
            vec!["title", "c1p1", "c1p2", "c2p1", "c3p1", "c3p2", "footer"]
        );
    }

    #[test]
    fn band_sort_is_total_order_on_overlapping_cycle() {
        // Classic cyclic overlap pattern that panics pairwise overlap comparators.
        let mut regions = vec![
            make_region("A", 100., 0., 50., 20.),
            make_region("B", 50., 10., 50., 20.),
            make_region("C", 0., 20., 50., 20.),
            make_region("D", 150., 5., 50., 20.),
            make_region("E", 20., 15., 50., 20.),
        ];
        // Duplicate several times to exercise driftsort paths with overlapping boxes.
        let base = regions.clone();
        for _ in 0..8 {
            regions.extend(base.clone());
        }
        sort_regions_reading_order(&mut regions);
        assert_eq!(regions.len(), 45);
        // Same-band RTL lines sort right-to-left while preserving strict weak order.
        let mut rtl_lines = vec![
            make_line("بالعالم", 10., 10., 80., 20.),
            make_line("مرحبا", 110., 12., 70., 20.),
        ];
        sort_ocr_lines_reading_order(&mut rtl_lines);
        assert_eq!(rtl_lines[0].text, "مرحبا");
        assert_eq!(rtl_lines[1].text, "بالعالم");
    }

    #[test]
    fn build_layout_regions_counts_only_leaf_coverage() {
        let lines = vec![
            make_line("r1", 10., 10., 100., 20.),
            make_line("r2", 10., 40., 100., 20.),
            make_line("r3", 10., 70., 100., 20.),
            make_line("r4", 10., 100., 100., 20.),
        ];
        // Only a giant container `table` box covers lines -> leaf coverage is 0% -> fallback.
        let table_only = vec![LayoutCandidate {
            bbox: RectF { x: 0., y: 0., w: 200., h: 200. },
            kind: "table".into(),
            score: 0.95,
        }];
        assert!(build_layout_regions(&lines, &table_only).is_empty());

        // Leaf `text` covers 3/4 (75% >= 70%) -> accepted.
        let leaf_ok = vec![LayoutCandidate {
            bbox: RectF { x: 0., y: 0., w: 150., h: 95. },
            kind: "text".into(),
            score: 0.90,
        }];
        assert!(!build_layout_regions(&lines, &leaf_ok).is_empty());
    }

    #[test]
    fn build_layout_regions_reattaches_clipped_first_line_to_body_bucket() {
        // Exact geometry from real Amazon bullet 5 where PP-DocLayout-M missed line 1.
        let lines = vec![
            make_line("【Versatile Indoor Application】Eliminate dangerous dark corners and create a safer,", 27., 553., 638., 18.),
            make_line("comfortable environment for your entire family with a dedicated night light. Whether used for", 21., 579., 720., 15.),
            make_line("bedside reading or nursing a baby, this reliable touch light provides soft, glare-free illumination", 19., 602., 730., 17.),
            make_line("that won't disturb others. Built for everyday convenience, these versatile puck lights are the ideal", 19., 625., 741., 18.),
            make_line("rechargeable night lights for under-counter, stair, nursery, or general cupboard lighting solutions", 19., 650., 740., 18.),
        ];
        let elements = vec![LayoutCandidate {
            bbox: RectF { x: 0., y: 572., w: 760., h: 97. },
            kind: "text".into(),
            score: 0.78,
        }];
        let regions = build_layout_regions(&lines, &elements);
        assert_eq!(regions.len(), 1, "clipped first line must merge back into its paragraph bucket");
        assert_eq!(regions[0].lines.len(), 5);
        assert!(regions[0].source_text.starts_with("【Versatile Indoor Application】"));
    }

    #[test]
    fn build_layout_regions_attaches_unassigned_drop_cap() {
        let lines = vec![
            make_line("T", 10., 10., 36., 48.), // unassigned drop cap
            make_line("he quick brown", 52., 12., 180., 18.),
            make_line("fox jumps over", 52., 34., 180., 18.),
            make_line("the lazy dog.", 10., 56., 222., 18.),
        ];
        let cands = vec![LayoutCandidate {
            bbox: RectF { x: 50., y: 10., w: 190., h: 68. },
            kind: "text".into(),
            score: 0.92,
        }];
        let regions = build_layout_regions(&lines, &cands);
        assert_eq!(regions.len(), 1);
        assert_eq!(regions[0].lines.len(), 4);
        assert_eq!(regions[0].lines[0].text, "T");
    }

    #[test]
    fn join_ocr_lines_multilingual_hyphen_and_punct() {
        let j = |parts: &[&str]| {
            let ls: Vec<OcrLine> = parts
                .iter()
                .enumerate()
                .map(|(i, t)| make_line(t, 0., i as f32 * 20., 100., 18.))
                .collect();
            join_ocr_lines(&ls)
        };
        assert_eq!(j(&["inter-", "national"]), "international");
        assert_eq!(j(&["soft\u{00AD}", "hyphen"]), "softhyphen");
        assert_eq!(j(&["well-", "known"]), "well-known");
        assert_eq!(j(&["self-", "driving"]), "self-driving");
        assert_eq!(j(&["E-", "Mail"]), "E-Mail");
        assert_eq!(j(&["10-", "20"]), "10-20");
        assert_eq!(j(&["l’", "économie"]), "l’économie");
        assert_eq!(j(&["d'", "accord"]), "d'accord");
        assert_eq!(j(&["你好，", "世界"]), "你好，世界");
        assert_eq!(j(&["Hello", ", world"]), "Hello, world");
        assert_eq!(j(&["مرحبا", "، بالعالم"]), "مرحبا، بالعالم");
        assert_eq!(j(&["Hello", "world"]), "Hello world");
        assert_eq!(j(&["你好", "世界"]), "你好世界");
    }
}
