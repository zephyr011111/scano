use super::*;
use std::{env, fs, path::{Path, PathBuf}};
use tokio::{process::{Child, Command}, sync::Mutex, time::{Instant, sleep, timeout}};

pub fn default_llm_models_dir() -> PathBuf {
    #[cfg(windows)]
    let (key, suffix) = ("LOCALAPPDATA", "Scano/models/llm");
    #[cfg(not(windows))]
    let (key, suffix) = ("HOME", ".local/share/scano/models/llm");
    PathBuf::from(env::var_os(key).unwrap_or_default()).join(suffix)
}

fn files(dir: &Path, ext: &str) -> Vec<PathBuf> {
    let mut paths: Vec<_> = fs::read_dir(dir).into_iter().flatten().flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|s| s.eq_ignore_ascii_case(ext)) && p.is_file())
        .collect();
    paths.sort();
    paths
}

const ICD_DIR: &str = "/usr/share/vulkan/icd.d";

pub fn detect_vulkan_icds() -> Vec<PathBuf> {
    files(Path::new(ICD_DIR), "json")
}

fn preferred(dir: &Path) -> Option<PathBuf> {
    ["nvidia_icd.x86_64.json", "nvidia_icd.json",
     "radeon_icd.x86_64.json", "radeon_icd.json"]
        .iter().map(|name| dir.join(name)).find(|p| p.is_file())
}

pub fn preferred_discrete_vulkan_icd() -> Option<PathBuf> {
    preferred(Path::new(ICD_DIR))
}

#[derive(Debug, Clone)]
pub struct LocalLlmEnv {
    pub llama_server: Option<PathBuf>,
    pub ollama: Option<PathBuf>,
    pub gguf_models: Vec<PathBuf>,
    pub vulkan_icd: Option<PathBuf>,
    pub models_dir: PathBuf,
}

fn executable(name: &str, local: Option<&Path>) -> Option<PathBuf> {
    let filename = format!("{name}{}", env::consts::EXE_SUFFIX);
    let path = env::var_os("PATH").unwrap_or_default();
    local.into_iter().map(Path::to_owned).chain(env::split_paths(&path))
        .map(|dir| dir.join(&filename)).find(|p| p.is_file())
}

pub fn inspect_local_llm(models_dir: &Path) -> LocalLlmEnv {
    LocalLlmEnv {
        llama_server: executable("llama-server", Some(models_dir)),
        ollama: executable("ollama", None),
        gguf_models: files(models_dir, "gguf"),
        vulkan_icd: preferred_discrete_vulkan_icd(),
        models_dir: models_dir.to_owned(),
    }
}

fn base_url(endpoint: &str) -> String {
    let url = endpoint.trim().trim_end_matches('/');
    if url.ends_with("/v1") { url.into() } else { format!("{url}/v1") }
}

fn compatible(url: &str, model: &str) -> Result<OpenAiCompatTranslator, TranslateError> {
    let mut engine = OpenAiCompatTranslator::new(&base_url(url), String::new(),
        model.into(), "Translate faithfully and concisely. No commentary.".into())?;
    engine.http = client().no_proxy().build()?;
    Ok(engine)
}

struct Server {
    child: Child,
    engine: OpenAiCompatTranslator,
    last_used: Instant,
    lifetime: Arc<()>,
}

type SharedServer = Arc<Mutex<Option<Server>>>;

pub struct LocalLlamaTranslator {
    direct: Option<OpenAiCompatTranslator>,
    model: String,
    models_dir: PathBuf,
    vulkan_icd: Option<PathBuf>,
    idle_timeout: Duration,
    server: SharedServer,
}

fn unavailable(error: impl std::fmt::Display) -> TranslateError {
    TranslateError::Unavailable(format!("llama-server: {error}"))
}

impl LocalLlamaTranslator {
    pub fn new(endpoint: &str, model: &str) -> Result<Self, TranslateError> {
        let model = model.trim();
        let direct = match endpoint.trim() {
            "" | "managed" => None,
            url if url.starts_with("http://") || url.starts_with("https://") => {
                Some(compatible(url, if model.is_empty() { "qwen2.5:3b" } else { model })?)
            }
            _ => return Err(unavailable("expected managed or an HTTP(S) URL")),
        };
        Ok(Self {
            direct, model: model.into(), models_dir: default_llm_models_dir(),
            vulkan_icd: None, idle_timeout: Duration::from_secs(180),
            server: SharedServer::default(),
        })
    }

    pub fn with_idle_timeout(mut self, duration: Duration) -> Self {
        self.idle_timeout = duration;
        self
    }

    pub fn with_models_dir(mut self, dir: PathBuf) -> Self {
        self.models_dir = dir;
        self
    }

    pub fn with_vulkan_icd(mut self, path: PathBuf) -> Self {
        self.vulkan_icd = Some(path);
        self
    }

    async fn start(&self) -> Result<Server, TranslateError> {
        let env = inspect_local_llm(&self.models_dir);
        let bin = env.llama_server.ok_or_else(|| unavailable("executable not found"))?;
        let path = Path::new(&self.model);
        let gguf = if path.is_file() {
            path
        } else {
            env.gguf_models.iter().find(|p| {
                p.file_name() == Some(self.model.as_ref()) || p.file_stem() == Some(self.model.as_ref())
            }).or_else(|| env.gguf_models.first())
                .ok_or_else(|| unavailable(format!("no GGUF in {}", self.models_dir.display())))?
        };
        let port = std::net::TcpListener::bind(("127.0.0.1", 0))
            .and_then(|listener| listener.local_addr()).map_err(unavailable)?.port();
        let url = format!("http://127.0.0.1:{port}");
        let engine = compatible(&url, &gguf.to_string_lossy())?;
        let mut cmd = Command::new(bin);
        cmd.arg("-m").arg(gguf).args(["--host", "127.0.0.1", "--port",
            &port.to_string(), "--ctx-size", "2048"]).kill_on_drop(true);
        #[cfg(target_os = "linux")]
        if let Some(icd) = self.vulkan_icd.as_ref().or(env.vulkan_icd.as_ref()) {
            cmd.env("VK_DRIVER_FILES", icd);
        }
        let mut child = cmd.spawn().map_err(unavailable)?;
        let health = format!("{url}/health");
        timeout(Duration::from_secs(30), async {
            loop {
                if let Some(status) = child.try_wait().map_err(unavailable)? {
                    return Err(unavailable(format!("exited during startup ({status})")));
                }
                if engine.http.get(&health).timeout(Duration::from_secs(1)).send().await
                    .is_ok_and(|r| r.status() == reqwest::StatusCode::OK) {
                    return Ok(());
                }
                sleep(Duration::from_millis(150)).await;
            }
        }).await.map_err(|_| unavailable("health check timed out after 30s"))??;
        Ok(Server { child, engine, last_used: Instant::now(), lifetime: Arc::new(()) })
    }

    fn watch_idle(&self, server: &Server) {
        let lifetime = Arc::downgrade(&server.lifetime);
        let weak = Arc::downgrade(&self.server);
        let idle = self.idle_timeout;
        tokio::spawn(async move {
            let mut delay = idle;
            loop {
                sleep(delay).await;
                let Some(shared) = weak.upgrade() else { break };
                let mut slot = shared.lock().await;
                let Some(server) = slot.as_mut() else { break };
                if lifetime.upgrade().is_none() { break }
                delay = idle.saturating_sub(server.last_used.elapsed());
                if delay.is_zero() {
                    let _ = server.child.kill().await;
                    *slot = None;
                    break;
                }
            }
        });
    }
}

#[async_trait]
impl Translator for LocalLlamaTranslator {
    async fn translate(&self, r: &TranslateRequest) -> Response {
        let mut out = response("local-llama", "Local Llama");
        if r.texts.is_empty() { return Ok(out); }
        let result = if let Some(engine) = &self.direct {
            engine.translate(r).await?
        } else {
            // Serialize managed inference with startup and idle shutdown.
            let mut slot = self.server.lock().await;
            if let Some(server) = slot.as_mut() {
                if server.child.try_wait().map_err(unavailable)?.is_some() {
                    *slot = None;
                }
            }
            if slot.is_none() {
                let server = self.start().await?;
                self.watch_idle(&server);
                *slot = Some(server);
            }
            let server = slot.as_mut().expect("initialized above");
            let result = server.engine.translate(r).await;
            server.last_used = Instant::now();
            result?
        };
        out.translations = result.translations;
        Ok(out)
    }
}

pub struct LocalNmtTranslator {
    http: Client,
    endpoint: String,
}

impl LocalNmtTranslator {
    fn request(&self, r: &TranslateRequest, text: &str) -> reqwest::RequestBuilder {
        self.http.post(&self.endpoint)
            .json(&json!({"q": text, "source": r.from, "target": r.to}))
    }

    pub fn new(endpoint: &str) -> Result<Self, TranslateError> {
        let endpoint = match endpoint.trim() {
            "" => "http://127.0.0.1:5000/translate",
            url => url,
        };
        Ok(Self { http: client().no_proxy().build()?, endpoint: endpoint.into() })
    }
}

fn nmt_text(value: &Value) -> Result<String, TranslateError> {
    if let Some(error) = value["error"].as_str() {
        return Err(TranslateError::Unavailable(format!("Local NMT: {error}")));
    }
    value["translatedText"].as_str().filter(|s| !s.trim().is_empty())
        .map(str::to_owned).ok_or(TranslateError::Invalid("Local NMT (expected translatedText)"))
}

#[async_trait]
impl Translator for LocalNmtTranslator {
    async fn translate(&self, r: &TranslateRequest) -> Response {
        let mut out = response("local-nmt", "Local NMT");
        for text in &r.texts {
            if text.trim().is_empty() {
                out.translations.push(text.clone());
                continue;
            }
            let value = self.request(r, text)
                .send().await?.error_for_status()?.json().await?;
            out.translations.push(nmt_text(&value)?);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use scano_core::config::TranslateProviderKind as Kind;

    #[test]
    fn ollama_url() {
        for suffix in ["", "/", "/v1", "/v1/"] {
            assert_eq!(base_url(&format!("http://127.0.0.1:11434{suffix}")),
                "http://127.0.0.1:11434/v1");
        }
        assert_eq!(base_url("https://host/api/"), "https://host/api/v1");
    }

    #[test]
    fn inspect_models_and_icd_priority() {
        let dir = env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        fs::create_dir(&dir).unwrap();
        assert_eq!(preferred(&dir), None);
        for name in ["radeon_icd.json", "radeon_icd.x86_64.json",
                     "nvidia_icd.json", "nvidia_icd.x86_64.json"] {
            fs::write(dir.join(name), "").unwrap();
            assert_eq!(preferred(&dir), Some(dir.join(name)));
        }
        let bin = dir.join(format!("llama-server{}", env::consts::EXE_SUFFIX));
        fs::write(&bin, "").unwrap();
        fs::write(dir.join("z.gguf"), "").unwrap();
        fs::write(dir.join("a.gguf"), "").unwrap();
        fs::create_dir(dir.join("skip.gguf")).unwrap();
        let info = inspect_local_llm(&dir);
        assert_eq!(info.llama_server, Some(bin));
        assert_eq!(info.gguf_models, [dir.join("a.gguf"), dir.join("z.gguf")]);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn nmt_response() {
        assert_eq!(nmt_text(&json!({"translatedText":"你好"})).unwrap(), "你好");
        for invalid in [json!({}), json!({"translatedText":" "}), json!({"error":"bad language"})] {
            assert!(nmt_text(&invalid).is_err());
        }
    }

    #[tokio::test]
    async fn local_profiles_without_keys() {
        for kind in [Kind::LocalLlama, Kind::LocalNmt] {
            let mut profile = TranslateProfile::new("local", kind);
            assert!(build_translator(&profile, None).is_some());
            profile.endpoint = Some("http://127.0.0.1:11434".into());
            let engine = build_translator(&profile, None).unwrap();
            let result = engine.translate(&TranslateRequest {
                texts: vec![], from: "en".into(), to: "zh".into(),
            }).await.unwrap();
            let id = if kind == Kind::LocalLlama { "local-llama" } else { "local-nmt" };
            assert_eq!(result.provider_id, id);
        }
    }

    #[test]
    fn local_defaults() {
        let llama = LocalLlamaTranslator::new("http://localhost:11434", "").unwrap();
        let engine = llama.direct.unwrap();
        assert_eq!(engine.endpoint, "http://localhost:11434/v1/chat/completions");
        assert_eq!(engine.model, "qwen2.5:3b");
        assert!(engine.api_key.is_empty());
        let managed = LocalLlamaTranslator::new("managed", "").unwrap();
        assert!(managed.direct.is_none());
        assert_eq!(managed.idle_timeout, Duration::from_secs(180));
        let nmt = LocalNmtTranslator::new("").unwrap();
        assert_eq!(nmt.endpoint, "http://127.0.0.1:5000/translate");
        let r = TranslateRequest { texts: vec![], from: "en".into(), to: "zh".into() };
        let req = nmt.request(&r, "hello").build().unwrap();
        let body: Value = serde_json::from_slice(req.body().unwrap().as_bytes().unwrap()).unwrap();
        assert_eq!(body, json!({"q":"hello","source":"en","target":"zh"}));
    }
}
