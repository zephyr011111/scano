use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    env, fs, io,
    path::{Path, PathBuf},
    sync::{OnceLock, RwLock},
    time::{Duration, Instant},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ProxyMode {
    #[default]
    System,
    Direct,
    Custom,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeProxyConfig {
    pub mode: ProxyMode,
    pub custom_proxy: String,
}

impl Default for RuntimeProxyConfig {
    fn default() -> Self {
        Self {
            mode: ProxyMode::System,
            custom_proxy: String::new(),
        }
    }
}

static RUNTIME_PROXY: OnceLock<RwLock<RuntimeProxyConfig>> = OnceLock::new();
#[cfg(target_os = "linux")]
static DESKTOP_PROXY_CACHE: OnceLock<RwLock<Option<(Instant, Option<String>)>>> = OnceLock::new();

pub fn set_runtime_proxy(mode: ProxyMode, custom_proxy: &str) {
    let lock = RUNTIME_PROXY.get_or_init(|| RwLock::new(RuntimeProxyConfig::default()));
    if let Ok(mut guard) = lock.write() {
        guard.mode = mode;
        guard.custom_proxy = custom_proxy.trim().to_string();
    }
    #[cfg(target_os = "linux")]
    if let Some(cache) = DESKTOP_PROXY_CACHE.get()
        && let Ok(mut g) = cache.write()
    {
        *g = None;
    }
}

pub fn runtime_proxy() -> RuntimeProxyConfig {
    RUNTIME_PROXY
        .get_or_init(|| RwLock::new(RuntimeProxyConfig::default()))
        .read()
        .map(|g| g.clone())
        .unwrap_or_default()
}

/// On Linux desktop sessions (GNOME), desktop-launched apps often lack shell
/// `HTTP_PROXY` / `HTTPS_PROXY` env vars even when System Proxy is enabled.
/// Read GNOME gsettings as a fallback (cached briefly to avoid repeated subprocess spawns).
#[cfg(target_os = "linux")]
pub fn detect_desktop_system_proxy() -> Option<String> {
    for key in ["HTTPS_PROXY", "https_proxy", "ALL_PROXY", "all_proxy", "HTTP_PROXY", "http_proxy"] {
        if env::var(key).ok().is_some_and(|v| !v.trim().is_empty()) {
            return None;
        }
    }
    let cache = DESKTOP_PROXY_CACHE.get_or_init(|| RwLock::new(None));
    if let Ok(g) = cache.read()
        && let Some((ts, ref cached)) = *g
        && ts.elapsed() < Duration::from_secs(10)
    {
        return cached.clone();
    }
    let gget = |schema: &str, key: &str| -> Option<String> {
        let out = std::process::Command::new("gsettings")
            .args(["get", schema, key])
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        Some(String::from_utf8_lossy(&out.stdout).trim().trim_matches('\'').to_string())
    };
    let detected = (|| {
        if gget("org.gnome.system.proxy", "mode")?.as_str() != "manual" {
            return None;
        }
        for (schema, scheme) in [
            ("org.gnome.system.proxy.http", "http"),
            ("org.gnome.system.proxy.https", "http"),
            ("org.gnome.system.proxy.socks", "socks5"),
        ] {
            let host = gget(schema, "host").unwrap_or_default();
            let port: u16 = gget(schema, "port").and_then(|p| p.parse().ok()).unwrap_or(0);
            if !host.is_empty() && port > 0 {
                return Some(format!("{scheme}://{host}:{port}"));
            }
        }
        None
    })();
    if let Ok(mut g) = cache.write() {
        *g = Some((Instant::now(), detected.clone()));
    }
    detected
}

#[cfg(not(target_os = "linux"))]
pub fn detect_desktop_system_proxy() -> Option<String> {
    None
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum OcrProviderKind { YoudaoFree, YoudaoCloud, Baidu, Tencent, LocalOar }

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum TranslateProviderKind {
    GoogleFree, BingFree, YoudaoFree, OpenAiCompat, DeepL, YoudaoCloud,
    Baidu, Tencent, Aliyun, LocalLlama, LocalNmt,
    BilibiliFree, MicrosoftFree, TransmartFree, IcibaFree, YandexFree,
    VolcengineFree, YoudaoWebFree,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Profile<K> {
    pub id: String,
    pub provider: K,
    pub endpoint: Option<String>,
    pub model: Option<String>,
}

impl<K> Profile<K> {
    pub fn new(id: &str, provider: K) -> Self {
        Self { id: id.into(), provider, endpoint: None, model: None }
    }
}

pub type OcrProfile = Profile<OcrProviderKind>;
pub type TranslateProfile = Profile<TranslateProviderKind>;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GeneralConfig {
    pub autostart: bool,
    pub history_limit: usize,
    pub language_direction: String,
    pub font_size: u8,
    pub ui_scale: u8,
    pub pin_shadow_color: String,
    pub pin_corner_radius: u8,
    pub pin_save_dir: String,
    pub proxy_mode: ProxyMode,
    pub use_system_proxy: bool,
    pub custom_proxy: String,
    pub popup_size: Option<[f32; 2]>,
    pub settings_size: Option<[f32; 2]>,
    pub ocr_size: Option<[f32; 2]>,
}

impl Default for GeneralConfig {
    fn default() -> Self {
        Self {
            autostart: false,
            history_limit: 200,
            language_direction: "auto-zh-en".into(),
            font_size: 18,
            ui_scale: 100,
            pin_shadow_color: "#1D4ED8".into(),
            pin_corner_radius: 8,
            pin_save_dir: String::new(),
            proxy_mode: ProxyMode::System,
            use_system_proxy: true,
            custom_proxy: String::new(),
            popup_size: None,
            settings_size: None,
            ocr_size: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HotkeyConfig {
    pub capture_translate: String,
    pub capture_ocr: String,
    pub text_popup: String,
    pub pin_overlay: String,
    pub to_popup_overlay: String,
}

impl Default for HotkeyConfig {
    fn default() -> Self {
        #[cfg(windows)]
        {
            Self {
                capture_translate: "Ctrl+Q".into(),
                capture_ocr: "Alt+Q".into(),
                text_popup: "Alt+W".into(),
                pin_overlay: "Ctrl+W".into(),
                to_popup_overlay: "Ctrl+E".into(),
            }
        }
        #[cfg(not(windows))]
        {
            Self {
                capture_translate: String::new(),
                capture_ocr: String::new(),
                text_popup: String::new(),
                pin_overlay: "Ctrl+W".into(),
                to_popup_overlay: "Ctrl+E".into(),
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub general: GeneralConfig,
    pub hotkeys: HotkeyConfig,
    pub ocr_profiles: Vec<OcrProfile>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub disabled_ocr_profiles: Vec<OcrProfile>,
    pub default_ocr_id: String,
    pub translate_profiles: Vec<TranslateProfile>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub disabled_translate_profiles: Vec<TranslateProfile>,
    pub screenshot_default_id: String,
    pub popup_enabled_ids: Vec<String>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            general: GeneralConfig::default(),
            hotkeys: HotkeyConfig::default(),
            ocr_profiles: vec![Profile::new("youdao", OcrProviderKind::YoudaoFree)],
            disabled_ocr_profiles: Vec::new(),
            default_ocr_id: "youdao".into(),
            translate_profiles: vec![
                Profile::new("youdao", TranslateProviderKind::YoudaoFree),
                Profile::new("volcengine", TranslateProviderKind::VolcengineFree),
                Profile::new("bing", TranslateProviderKind::BingFree),
                Profile::new("youdao_web", TranslateProviderKind::YoudaoWebFree),
            ],
            disabled_translate_profiles: Vec::new(),
            screenshot_default_id: "youdao".into(),
            popup_enabled_ids: vec!["volcengine".into(), "bing".into()],
        }
    }
}

/// Platform implementations store credentials separately from config.toml.
pub trait SecretStore {
    fn get(&self, key: &str) -> io::Result<Option<String>>;
    fn set(&mut self, key: &str, value: &str) -> io::Result<()>;
    fn delete(&mut self, _key: &str) -> io::Result<()> {
        Ok(())
    }
}

#[derive(Serialize, Deserialize)]
struct Backup {
    #[serde(flatten)]
    config: AppConfig,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    secrets: BTreeMap<String, String>,
}

fn invalid(error: impl ToString) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error.to_string())
}

impl AppConfig {
    pub fn default_path() -> io::Result<PathBuf> {
        let (key, relative) = if cfg!(windows) {
            ("APPDATA", "Scano/config.toml")
        } else {
            ("HOME", ".config/scano/config.toml")
        };
        env::var_os(key).filter(|s| !s.is_empty()).map(|s| PathBuf::from(s).join(relative))
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, key))
    }

    pub fn load(path: impl AsRef<Path>) -> io::Result<Self> {
        toml::from_str(&fs::read_to_string(path)?).map_err(invalid)
    }

    pub fn save(&self, path: impl AsRef<Path>) -> io::Result<()> {
        let path = path.as_ref();
        if let Some(parent) = path.parent() { fs::create_dir_all(parent)?; }
        fs::write(path, toml::to_string_pretty(self).map_err(invalid)?)
    }

    fn keys(&self) -> impl Iterator<Item = String> + '_ {
        self.ocr_profiles
            .iter()
            .chain(self.disabled_ocr_profiles.iter())
            .map(|p| format!("ocr/{}", p.id))
            .chain(
                self.translate_profiles
                    .iter()
                    .chain(self.disabled_translate_profiles.iter())
                    .map(|p| format!("translate/{}", p.id)),
            )
    }

    /// Unredacted backups contain plaintext credentials.
    pub fn export(&self, store: &dyn SecretStore, redact: bool) -> io::Result<String> {
        let mut backup = Backup { config: self.clone(), secrets: BTreeMap::new() };
        if !redact {
            for key in self.keys() {
                if let Some(value) = store.get(&key)? { backup.secrets.insert(key, value); }
            }
        }
        toml::to_string_pretty(&backup).map_err(invalid)
    }

    pub fn import(data: &str, store: &mut dyn SecretStore, redact: bool) -> io::Result<Self> {
        let backup: Backup = toml::from_str(data).map_err(invalid)?;
        if !redact {
            for key in backup.config.keys() {
                if let Some(value) = backup.secrets.get(&key) { store.set(&key, value)?; }
            }
        }
        Ok(backup.config)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    impl SecretStore for BTreeMap<String, String> {
        fn get(&self, key: &str) -> io::Result<Option<String>> { Ok(self.get(key).cloned()) }
        fn set(&mut self, key: &str, value: &str) -> io::Result<()> {
            self.insert(key.into(), value.into());
            Ok(())
        }
        fn delete(&mut self, key: &str) -> io::Result<()> {
            self.remove(key);
            Ok(())
        }
    }

    #[test]
    fn roundtrip() {
        let mut cfg = AppConfig::default();
        assert!(!cfg.general.autostart);
        assert_eq!(cfg.general.history_limit, 200);
        cfg.hotkeys.capture_ocr = "Ctrl+O".into();
        let file = env::temp_dir().join(format!("scano-test-{}.toml", std::process::id()));
        cfg.save(&file).unwrap();
        assert_eq!(AppConfig::load(&file).unwrap(), cfg);
        fs::remove_file(file).unwrap();
        let keys = BTreeMap::from([("ocr/youdao".into(), "private".into())]);
        assert!(!cfg.export(&keys, true).unwrap().contains("private"));
        let data = cfg.export(&keys, false).unwrap();
        let mut dest = BTreeMap::new();
        assert_eq!(AppConfig::import(&data, &mut dest, true).unwrap(), cfg);
        assert!(dest.is_empty());
        AppConfig::import(&data, &mut dest, false).unwrap();
        assert_eq!(keys, dest);
    }

    #[test]
    fn legacy_retired_providers_still_deserialize() {
        let legacy = r#"
default_ocr_id = "youdao"
screenshot_default_id = "volcengine"
popup_enabled_ids = ["volcengine"]

[[translate_profiles]]
id = "old-transmart"
provider = "TransmartFree"

[[translate_profiles]]
id = "old-iciba"
provider = "IcibaFree"

[[translate_profiles]]
id = "old-llama"
provider = "LocalLlama"

[[translate_profiles]]
id = "old-nmt"
provider = "LocalNmt"
"#;
        let cfg: AppConfig = toml::from_str(legacy).unwrap();
        assert_eq!(cfg.translate_profiles.len(), 4);
        assert_eq!(cfg.translate_profiles[0].provider, TranslateProviderKind::TransmartFree);
        assert_eq!(cfg.translate_profiles[1].provider, TranslateProviderKind::IcibaFree);
        assert_eq!(cfg.translate_profiles[2].provider, TranslateProviderKind::LocalLlama);
        assert_eq!(cfg.translate_profiles[3].provider, TranslateProviderKind::LocalNmt);
    }

    #[test]
    fn runtime_proxy_updates_cleanly() {
        set_runtime_proxy(ProxyMode::Custom, "  http://127.0.0.1:7890  ");
        let got = runtime_proxy();
        assert_eq!(got.mode, ProxyMode::Custom);
        assert_eq!(got.custom_proxy, "http://127.0.0.1:7890");
        set_runtime_proxy(ProxyMode::System, "");
        assert_eq!(runtime_proxy().mode, ProxyMode::System);
    }
}
