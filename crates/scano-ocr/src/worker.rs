use crate::{OcrError, OcrLine, OcrOutput, OcrRegionResult, local};
use image::RgbImage;
use serde::{Deserialize, Serialize};
use std::{
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

const STREAM_FLAG: u32 = 1 << 31;

#[derive(Serialize, Deserialize)]
struct WorkerReply {
    ok: bool,
    #[serde(default)]
    is_partial: bool,
    lines: Vec<OcrLine>,
    #[serde(default)]
    regions: Vec<OcrRegionResult>,
    error: Option<String>,
    ep: String,
    elapsed_ms: u64,
}

fn write_frame(w: &mut impl Write, payload: &[u8]) -> io::Result<()> {
    let len = u32::try_from(payload.len())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "frame too large"))?;
    w.write_all(&len.to_le_bytes())?;
    w.write_all(payload)?;
    w.flush()
}

fn read_frame(r: &mut impl Read) -> io::Result<Option<Vec<u8>>> {
    let mut len_buf = [0u8; 4];
    match r.read_exact(&mut len_buf) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    }
    let len = u32::from_le_bytes(len_buf) as usize;
    let mut buf = vec![0u8; len];
    r.read_exact(&mut buf)?;
    Ok(Some(buf))
}

/// Runs the isolated `_ocr_worker` loop over stdin/stdout (logs go to stderr).
pub fn run_ocr_worker(models_dir: &Path) -> io::Result<()> {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut r = io::BufReader::new(stdin.lock());
    let mut w = io::BufWriter::new(stdout.lock());

    let mut engine: Option<(local::LoadedLocalOcr, String)> = None;

    loop {
        let mut header = [0u8; 12];
        match r.read_exact(&mut header) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(e),
        }
        let width = u32::from_le_bytes(header[0..4].try_into().unwrap());
        let height = u32::from_le_bytes(header[4..8].try_into().unwrap());
        let len = u32::from_le_bytes(header[8..12].try_into().unwrap()) as usize;
        // Warmup sentinel: pre-load models and compile GPU shaders during drag-selection.
        if width == u32::MAX && height == 0 && len == 0 {
            let t0 = Instant::now();
            if engine.is_none() {
                match local::load_with_ep(models_dir) {
                    Ok(loaded) => {
                        local::warmup_loaded(&loaded.0);
                        engine = Some(loaded);
                    }
                    Err(e) => {
                        let reply = WorkerReply {
                            ok: false,
                            is_partial: false,
                            lines: Vec::new(),
                            regions: Vec::new(),
                            error: Some(e.to_string()),
                            ep: "none".into(),
                            elapsed_ms: t0.elapsed().as_millis() as u64,
                        };
                        let bytes = serde_json::to_vec(&reply).unwrap_or_default();
                        write_frame(&mut w, &bytes)?;
                        continue;
                    }
                }
            }
            let ep = engine.as_ref().map_or_else(|| "none".into(), |(_, e)| e.clone());
            let reply = WorkerReply {
                ok: true,
                is_partial: false,
                lines: Vec::new(),
                regions: Vec::new(),
                error: None,
                ep,
                elapsed_ms: t0.elapsed().as_millis() as u64,
            };
            let bytes = serde_json::to_vec(&reply).unwrap_or_default();
            write_frame(&mut w, &bytes)?;
            continue;
        }
        let streaming = (width & STREAM_FLAG) != 0;
        let width = width & !STREAM_FLAG;
        if width == 0 || height == 0 {
            break;
        }
        let expected = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(3))
            .unwrap_or(usize::MAX);
        if len != expected {
            let reply = WorkerReply {
                ok: false,
                is_partial: false,
                lines: Vec::new(),
                regions: Vec::new(),
                error: Some("invalid RGB frame size".into()),
                ep: String::new(),
                elapsed_ms: 0,
            };
            let bytes = serde_json::to_vec(&reply).unwrap_or_default();
            write_frame(&mut w, &bytes)?;
            break;
        }
        let mut buf = vec![0u8; len];
        r.read_exact(&mut buf)?;

        let t0 = Instant::now();
        if engine.is_none() {
            match local::load_with_ep(models_dir) {
                Ok(loaded) => engine = Some(loaded),
                Err(e) => {
                    let reply = WorkerReply {
                        ok: false,
                        is_partial: false,
                        lines: Vec::new(),
                        regions: Vec::new(),
                        error: Some(e.to_string()),
                        ep: "none".into(),
                        elapsed_ms: t0.elapsed().as_millis() as u64,
                    };
                    let bytes = serde_json::to_vec(&reply).unwrap_or_default();
                    write_frame(&mut w, &bytes)?;
                    continue;
                }
            }
        }
        let (ocr, ep) = engine.as_ref().unwrap();
        let reply = match RgbImage::from_raw(width, height, buf) {
            Some(rgb) => {
                let res = if streaming {
                    let ep_partial = ep.clone();
                    let mut emit = |partial: OcrOutput| {
                        let p_reply = WorkerReply {
                            ok: true,
                            is_partial: true,
                            lines: partial.lines,
                            regions: partial.regions,
                            error: None,
                            ep: ep_partial.clone(),
                            elapsed_ms: t0.elapsed().as_millis() as u64,
                        };
                        let bytes = serde_json::to_vec(&p_reply).unwrap_or_default();
                        let _ = write_frame(&mut w, &bytes);
                    };
                    local::predict_rgb_streaming_inner(ocr, rgb, Some(&mut emit))
                } else {
                    local::predict_rgb_inner(ocr, rgb)
                };
                match res {
                    Ok(out) => WorkerReply {
                        ok: true,
                        is_partial: false,
                        lines: out.lines,
                        regions: out.regions,
                        error: None,
                        ep: ep.clone(),
                        elapsed_ms: t0.elapsed().as_millis() as u64,
                    },
                    Err(e) => WorkerReply {
                        ok: false,
                        is_partial: false,
                        lines: Vec::new(),
                        regions: Vec::new(),
                        error: Some(e.to_string()),
                        ep: ep.clone(),
                        elapsed_ms: t0.elapsed().as_millis() as u64,
                    },
                }
            }
            None => WorkerReply {
                ok: false,
                is_partial: false,
                lines: Vec::new(),
                regions: Vec::new(),
                error: Some("RGB buffer mismatch".into()),
                ep: ep.clone(),
                elapsed_ms: t0.elapsed().as_millis() as u64,
            },
        };
        let bytes = serde_json::to_vec(&reply).unwrap_or_default();
        write_frame(&mut w, &bytes)?;
    }
    Ok(())
}

struct ChildProcess {
    child: Child,
    stdin: ChildStdin,
    stdout: ChildStdout,
    force_cpu: bool,
}

impl ChildProcess {
    fn shutdown(mut self) {
        let _ = self.stdin.write_all(&[0u8; 12]);
        let _ = self.stdin.flush();
        drop(self.stdin);
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

struct WorkerState {
    proc: Option<ChildProcess>,
    generation: u64,
}

/// Manages an isolated `scano _ocr_worker` child process on Linux so the main
/// GUI process stays locked to the integrated GPU while OCR uses the discrete
/// Vulkan GPU (e.g. NVIDIA GTX 1650) and fully releases VRAM on idle exit.
pub struct WorkerOcrClient {
    models_dir: PathBuf,
    idle_timeout: Duration,
    state: Arc<Mutex<WorkerState>>,
}

impl WorkerOcrClient {
    pub fn new(models_dir: PathBuf) -> Self {
        Self {
            models_dir,
            idle_timeout: Duration::from_secs(600),
            state: Arc::new(Mutex::new(WorkerState {
                proc: None,
                generation: 0,
            })),
        }
    }

    pub fn unload(&self) {
        if let Ok(mut s) = self.state.lock() {
            s.generation = s.generation.wrapping_add(1);
            if let Some(p) = s.proc.take() {
                p.shutdown();
            }
        }
    }

    /// Spawns and warms the OCR worker in the background while the user is dragging
    /// the screenshot selection rectangle so cold-start latency is completely hidden.
    pub async fn prewarm(&self) {
        let dir = self.models_dir.clone();
        if !local::inspect_local_ocr(&dir).ready {
            return;
        }
        let state = self.state.clone();
        let timeout = self.idle_timeout;
        let _ = tokio::task::spawn_blocking(move || {
            let Ok(mut guard) = state.lock() else { return };
            if guard.proc.is_some() {
                return;
            }
            let Ok(mut proc) = Self::spawn(&dir, false) else { return };
            let mut header = [0u8; 12];
            header[0..4].copy_from_slice(&u32::MAX.to_le_bytes());
            if proc.stdin.write_all(&header).and_then(|()| proc.stdin.flush()).is_ok()
                && let Ok(Some(frame)) = read_frame(&mut proc.stdout)
                && let Ok(reply) = serde_json::from_slice::<WorkerReply>(&frame)
                && reply.ok
            {
                eprintln!("[scano-ocr] prewarmed worker ep={} in {}ms", reply.ep, reply.elapsed_ms);
                guard.proc = Some(proc);
                guard.generation = guard.generation.wrapping_add(1);
                let generation = guard.generation;
                let weak = Arc::downgrade(&state);
                tokio::spawn(async move {
                    tokio::time::sleep(timeout).await;
                    let _ = tokio::task::spawn_blocking(move || {
                        if let Some(st) = weak.upgrade()
                            && let Ok(mut g) = st.lock()
                            && g.generation == generation
                            && let Some(p) = g.proc.take()
                        {
                            p.shutdown();
                        }
                    })
                    .await;
                });
            } else {
                proc.shutdown();
            }
        })
        .await;
    }

    fn spawn(models_dir: &Path, force_cpu: bool) -> Result<ChildProcess, OcrError> {
        let exe = std::env::current_exe().map_err(|e| OcrError::Provider(e.to_string()))?;
        let mut cmd = Command::new(exe);
        cmd.arg("_ocr_worker")
            .arg(models_dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            // Strip GUI Vulkan overrides so the worker can see the discrete GPU.
            .env_remove("VK_DRIVER_FILES")
            .env_remove("VK_ICD_FILENAMES")
            .env_remove("VK_ADD_DRIVER_FILES")
            .env_remove("WGPU_POWER_PREF")
            .env_remove("WGPU_POWER_PREFERENCE");

        if force_cpu {
            cmd.env("SCANO_OCR_EP", "cpu");
        } else if let Some(icd) = local::preferred_discrete_vulkan_icd() {
            cmd.env("VK_DRIVER_FILES", icd);
        } else {
            // No discrete GPU ICD found (only slow integrated GPU): prefer CPU to avoid regression.
            cmd.env("SCANO_OCR_EP", "cpu");
        }

        let mut child = cmd.spawn().map_err(|e| OcrError::Provider(e.to_string()))?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| OcrError::Provider("failed to open worker stdin".into()))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| OcrError::Provider("failed to open worker stdout".into()))?;
        Ok(ChildProcess {
            child,
            stdin,
            stdout,
            force_cpu,
        })
    }

    fn call_once(
        proc: &mut ChildProcess,
        rgb: &RgbImage,
        mut on_partial: Option<&mut dyn FnMut(OcrOutput)>,
    ) -> Result<WorkerReply, OcrError> {
        let w = rgb.width() | if on_partial.is_some() { STREAM_FLAG } else { 0 };
        let h = rgb.height();
        let raw = rgb.as_raw();
        let len = u32::try_from(raw.len())
            .map_err(|_| OcrError::Provider("image too large for worker".into()))?;
        let mut header = [0u8; 12];
        header[0..4].copy_from_slice(&w.to_le_bytes());
        header[4..8].copy_from_slice(&h.to_le_bytes());
        header[8..12].copy_from_slice(&len.to_le_bytes());
        proc.stdin
            .write_all(&header)
            .and_then(|()| proc.stdin.write_all(raw))
            .and_then(|()| proc.stdin.flush())
            .map_err(|e| OcrError::Provider(e.to_string()))?;
        loop {
            let frame = read_frame(&mut proc.stdout)
                .map_err(|e| OcrError::Provider(e.to_string()))?
                .ok_or_else(|| OcrError::Provider("OCR worker exited unexpectedly".into()))?;
            let reply = serde_json::from_slice::<WorkerReply>(&frame)
                .map_err(|e| OcrError::Provider(e.to_string()))?;
            if reply.ok && reply.is_partial {
                if let Some(cb) = on_partial.as_mut() {
                    cb(OcrOutput {
                        lines: reply.lines,
                        regions: reply.regions,
                        provider_id: "local-oar".into(),
                        ..Default::default()
                    });
                }
                continue;
            }
            return Ok(reply);
        }
    }

    pub async fn recognize_rgb(&self, rgb: RgbImage) -> Result<OcrOutput, OcrError> {
        self.recognize_rgb_inner(rgb, None).await
    }

    pub async fn recognize_rgb_streaming<F>(
        &self,
        rgb: RgbImage,
        on_partial: F,
    ) -> Result<OcrOutput, OcrError>
    where
        F: FnMut(OcrOutput) + Send + 'static,
    {
        self.recognize_rgb_inner(rgb, Some(Box::new(on_partial))).await
    }

    async fn recognize_rgb_inner(
        &self,
        rgb: RgbImage,
        mut on_partial: Option<Box<dyn FnMut(OcrOutput) + Send + 'static>>,
    ) -> Result<OcrOutput, OcrError> {
        let state = self.state.clone();
        let dir = self.models_dir.clone();
        let timeout = self.idle_timeout;
        tokio::task::spawn_blocking(move || {
            let mut guard = state.lock().map_err(|e| OcrError::Provider(e.to_string()))?;
            if guard.proc.is_none() {
                guard.proc = Some(Self::spawn(&dir, false)?);
            }
            let first_try = {
                let p = guard.proc.as_mut().unwrap();
                let cb = on_partial
                    .as_mut()
                    .map(|b| b.as_mut() as &mut dyn FnMut(OcrOutput));
                Self::call_once(p, &rgb, cb)
            };
            let reply = match first_try {
                Ok(r) if r.ok => r,
                err_or_fail => {
                    let was_gpu = guard.proc.as_ref().is_some_and(|p| !p.force_cpu);
                    if let Some(p) = guard.proc.take() {
                        p.shutdown();
                    }
                    if was_gpu {
                        eprintln!("[scano-ocr] GPU worker failed, retrying once on CPU worker");
                        let mut cpu_proc = Self::spawn(&dir, true)?;
                        let cb = on_partial
                            .as_mut()
                            .map(|b| b.as_mut() as &mut dyn FnMut(OcrOutput));
                        let retry = Self::call_once(&mut cpu_proc, &rgb, cb)?;
                        guard.proc = Some(cpu_proc);
                        retry
                    } else {
                        match err_or_fail {
                            Ok(r) => r,
                            Err(e) => return Err(e),
                        }
                    }
                }
            };
            guard.generation = guard.generation.wrapping_add(1);
            let generation = guard.generation;
            let weak = Arc::downgrade(&state);
            tokio::spawn(async move {
                tokio::time::sleep(timeout).await;
                let _ = tokio::task::spawn_blocking(move || {
                    if let Some(st) = weak.upgrade() {
                        if let Ok(mut g) = st.lock() {
                            if g.generation == generation {
                                if let Some(p) = g.proc.take() {
                                    p.shutdown();
                                }
                            }
                        }
                    }
                })
                .await;
            });
            if !reply.ok {
                return Err(OcrError::Provider(
                    reply.error.unwrap_or_else(|| "OCR worker failed".into()),
                ));
            }
            eprintln!(
                "[scano-ocr] worker ep={} elapsed={}ms lines={} regions={}",
                reply.ep,
                reply.elapsed_ms,
                reply.lines.len(),
                reply.regions.len()
            );
            Ok(OcrOutput {
                lines: reply.lines,
                regions: reply.regions,
                provider_id: "local-oar".into(),
                ..Default::default()
            })
        })
        .await
        .map_err(|e| OcrError::Provider(e.to_string()))?
    }
}
