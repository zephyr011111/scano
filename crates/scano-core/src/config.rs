use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, env, fs, io, path::{Path, PathBuf}};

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
    pub pin_shadow_color: String,
    pub pin_corner_radius: u8,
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
            pin_shadow_color: "#3B82F6".into(),
            pin_corner_radius: 8,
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
            }
        }
        #[cfg(not(windows))]
        {
            Self {
                capture_translate: String::new(),
                capture_ocr: String::new(),
                text_popup: String::new(),
                pin_overlay: "Ctrl+W".into(),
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
    pub default_ocr_id: String,
    pub translate_profiles: Vec<TranslateProfile>,
    pub screenshot_default_id: String,
    pub popup_enabled_ids: Vec<String>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            general: GeneralConfig::default(),
            hotkeys: HotkeyConfig::default(),
            ocr_profiles: vec![Profile::new("youdao", OcrProviderKind::YoudaoFree)],
            default_ocr_id: "youdao".into(),
            translate_profiles: vec![
                Profile::new("youdao", TranslateProviderKind::YoudaoFree),
                Profile::new("volcengine", TranslateProviderKind::VolcengineFree),
                Profile::new("bing", TranslateProviderKind::BingFree),
                Profile::new("google", TranslateProviderKind::GoogleFree),
                Profile::new("youdao_web", TranslateProviderKind::YoudaoWebFree),
            ],
            screenshot_default_id: "youdao".into(),
            popup_enabled_ids: vec!["volcengine".into(), "bing".into(), "google".into()],
        }
    }
}

/// Platform implementations store credentials separately from config.toml.
pub trait SecretStore {
    fn get(&self, key: &str) -> io::Result<Option<String>>;
    fn set(&mut self, key: &str, value: &str) -> io::Result<()>;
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
        self.ocr_profiles.iter().map(|p| format!("ocr/{}", p.id))
            .chain(self.translate_profiles.iter().map(|p| format!("translate/{}", p.id)))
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
}
