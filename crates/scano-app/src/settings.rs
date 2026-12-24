use crate::{
    icons::window_controls,
    theme::{self, Tide},
};
use iced::{
    Center, Element, Fill, Font, Padding, Task,
    widget::{
        Space, button, checkbox, column, container, mouse_area, pick_list, row, rule, scrollable,
        text, text_input,
    },
};
use scano_core::{config::*, history::HistoryStore};
use scano_platform::{autostart, desktop, hotkeys, secrets::SystemSecretStore};
use std::{fs, io, path::PathBuf, sync::Arc};
use TranslateProviderKind as T;
use OcrProviderKind as O;

const PAGES: [&str; 7] = [
    "常规",
    "快捷键",
    "翻译源",
    "文字识别",
    "离线能力",
    "翻译历史",
    "关于",
];
const PAGE_SUBTITLES: [&str; 7] = [
    "基础行为、贴图外观、网络代理与配置备份",
    #[cfg(windows)]
    "点击按键框录制快捷键，按 Esc 取消，按 Backspace 清除",
    #[cfg(not(windows))]
    "配置贴图快捷键与桌面系统全局快捷键命令",
    "管理已启用的翻译服务、默认源与失败回落顺序",
    "管理截图文字识别 (OCR) 引擎与失败回落顺序",
    "管理本地文字识别、本地大模型与离线词典",
    "搜索与清理主窗口翻译记录",
    "应用版本与本地运行目录",
];
const TRANS: [T; 17] = [
    T::VolcengineFree,
    T::BingFree,
    T::GoogleFree,
    T::YoudaoWebFree,
    T::BilibiliFree,
    T::MicrosoftFree,
    T::YoudaoFree,
    T::IcibaFree,
    T::YandexFree,
    T::OpenAiCompat,
    T::DeepL,
    T::YoudaoCloud,
    T::Baidu,
    T::Tencent,
    T::Aliyun,
    T::LocalLlama,
    T::LocalNmt,
];
const BUILTIN_FREE_TRANSLATORS: [(&str, T); 9] = [
    ("youdao", T::YoudaoFree),
    ("volcengine", T::VolcengineFree),
    ("bing", T::BingFree),
    ("google", T::GoogleFree),
    ("youdao_web", T::YoudaoWebFree),
    ("bilibili", T::BilibiliFree),
    ("microsoft", T::MicrosoftFree),
    ("iciba", T::IcibaFree),
    ("yandex", T::YandexFree),
];
const TRADITIONAL: [T; 5] = [T::DeepL, T::YoudaoCloud, T::Baidu, T::Tencent, T::Aliyun];
const LLM: [T; 2] = [T::OpenAiCompat, T::LocalLlama];
const OCR: [O; 5] =
    [O::YoudaoFree, O::YoudaoCloud, O::Baidu, O::Tencent, O::LocalOar];

#[derive(Clone,Debug)]
pub enum Event {
    Page(usize),
    Auto(bool),
    AutoSynced(bool),
    AutoDone(std::result::Result<bool, String>),
    Limit(String),
    SaveLimit,
    FontSize(u8),
    PinShadowPreset(&'static str),
    PinShadowInput(String),
    SavePinShadow,
    PinCornerInput(String),
    SavePinCorner,
    PinCornerStep(i8),
    PinSaveDirInput(String),
    SavePinSaveDir,
    ToggleSystemProxy(bool),
    CustomProxyInput(String),
    SaveCustomProxy,
    DragWindow,
    MinimizeWindow,
    MaximizeWindow,
    ShowWindowMenu,
    CloseWindow,
    Open(PathBuf),
    Export(bool),
    Import,
    #[allow(dead_code)]
    CopyCommand(String),
    #[allow(dead_code)]
    Portal,
    #[allow(dead_code)]
    AuthorizeScreenshot,
    StartRecordHotkey(usize),
    ClearHotkey(usize),
    ResetHotkeys,
    Search(String),
    Clear,
    Action(usize, Op),
    New,
    TranslateCategory(bool),
    Provider(String),
    Input(Field, String),
    Save,
    Status(String),
    RefreshOffline,
    DownloadOcr,
    OcrDownloaded(std::result::Result<scano_ocr::LocalOcrStatus, String>),
    ClearOcr,
    AddLocalOcr,
    AddLocalOllama,
    AddManagedLlama,
    AddQuickFree(&'static str, T),
}
#[derive(Clone,Copy,Debug)]
pub enum Op { Up, Down, Default, Popup, Delete, Edit, Probe, }
#[derive(Clone,Copy,Debug)]
pub enum Field { Name, Url, Model, Prompt, Key, }
use Event::*;

#[derive(Default)]
struct Form {
    is_llm: bool,
    editing: Option<String>,
    name: String,
    kind: String,
    url: String,
    model: String,
    prompt: String,
    key: String,
}
pub struct SettingsState {
    page: usize,
    limit: String,
    pin_shadow_input: String,
    pin_corner_input: String,
    pin_save_dir_input: String,
    custom_proxy_input: String,
    auto: bool,
    form: Form,
    status: String,
    history: HistoryStore,
    query: String,
    pub cleared: bool,
    pub hotkeys_changed: bool,
    recording_hotkey: Option<usize>,
    local_ocr: scano_ocr::LocalOcrStatus,
    local_llm: scano_translate::LocalLlmEnv,
    downloading_ocr: bool,
}
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

// Profile has no prompt field. Keep the optional prompt after the single-line
// model identifier so AppConfig backups round-trip it without schema changes.
pub fn split_prompt(p: &TranslateProfile) -> (TranslateProfile, String) {
    let mut profile = p.clone();
    let mut prompt = String::new();
    if let Some((model, value)) =
            p.model.as_deref().and_then(|s| s.split_once('\n')) {
        profile.model = optional(model);
        prompt = value.into();
    }
    (profile, prompt)
}
fn home() -> PathBuf { std::env::home_dir().unwrap_or_default() }
fn data() -> PathBuf {
    if cfg!(windows) {
        PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("Scano")
    } else { home().join(".local/share/scano") }
}
fn backup() -> PathBuf { home().join("scano-export.toml") }
fn ocr_provider_label(kind: &str) -> &str {
    match kind {
        "YoudaoFree" => "有道免费 OCR",
        "YoudaoCloud" => "有道智云 OCR",
        "Baidu" => "百度 OCR",
        "Tencent" => "腾讯云 OCR",
        "LocalOar" => "本地离线 OCR (PP-OCR)",
        other => other,
    }
}

fn translate_provider_label(kind: &str) -> &str {
    match kind {
        "VolcengineFree" => "火山翻译 (免 Key)",
        "BingFree" => "必应翻译 (免 Key)",
        "GoogleFree" => "Google 翻译 (免 Key)",
        "YoudaoWebFree" => "有道网页翻译 (免 Key)",
        "YoudaoFree" => "有道截图一体化 (免 Key)",
        "OpenAiCompat" => "OpenAI 兼容大模型",
        "DeepL" => "DeepL 翻译",
        "YoudaoCloud" => "有道智云翻译",
        "Baidu" => "百度翻译",
        "Tencent" => "腾讯云翻译",
        "Aliyun" => "阿里云翻译",
        "LocalLlama" => "本地大模型 (Ollama / llama.cpp)",
        "LocalNmt" => "本地轻量翻译 (NMT)",
        "BilibiliFree" => "哔哩哔哩翻译 (Index-Translate)",
        "MicrosoftFree" => "微软翻译 (免 Key)",
        "IcibaFree" => "金山词霸 (免 Key)",
        "YandexFree" => "Yandex 翻译 (免 Key)",
        other => other,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ProviderOption(String, bool);

impl std::fmt::Display for ProviderOption {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(if self.1 {
            ocr_provider_label(&self.0)
        } else {
            translate_provider_label(&self.0)
        })
    }
}

fn profile_display_title(id: &str, kind: &str, ocr: bool) -> (String, Option<String>) {
    let label = if ocr {
        ocr_provider_label(kind)
    } else {
        translate_provider_label(kind)
    };
    let clean_label = label.trim_end_matches(" (免 Key)");
    let is_builtin_id = matches!(
        id,
        "youdao" | "volcengine" | "bing" | "google" | "youdao_web"
            | "bilibili" | "microsoft" | "iciba" | "yandex" | "local-ocr"
    );
    if is_builtin_id || id == label || id == clean_label {
        let sub = label
            .contains("免 Key")
            .then(|| "免 Key 内置".to_string());
        (clean_label.to_string(), sub)
    } else {
        (id.to_string(), Some(clean_label.to_string()))
    }
}

fn section_title<'a>(label: &'a str) -> iced::widget::Text<'a> {
    text(label)
        .size(15.5)
        .font(theme::ui_semibold())
        .color(theme::INK)
}

fn is_llm(kind: &str) -> bool {
    matches!(kind, "OpenAiCompat" | "LocalLlama")
}

impl Form {
    fn select(&mut self, kind: String, ocr: bool) {
        let label = if ocr { ocr_provider_label } else { translate_provider_label };
        if self.name.trim().is_empty() || (self.editing.is_none() && self.name == label(&self.kind)) {
            self.name = label(&kind).into();
        }
        if self.kind != kind {
            self.key.clear();
            self.url.clear();
            self.model.clear();
            self.is_llm = is_llm(&kind);
            if !self.is_llm {
                self.prompt.clear();
            } else if self.prompt.is_empty() {
                self.prompt = scano_translate::DEFAULT_LLM_PROMPT.into();
            }
            if kind == "LocalLlama" {
                self.url = "http://127.0.0.1:11434".into();
                self.model = "qwen2.5:3b".into();
            }
            self.kind = kind;
        }
    }
}

fn is_modifier_code(code: iced::keyboard::key::Code) -> bool {
    use iced::keyboard::key::Code;
    matches!(
        code,
        Code::ControlLeft
            | Code::ControlRight
            | Code::AltLeft
            | Code::AltRight
            | Code::ShiftLeft
            | Code::ShiftRight
            | Code::SuperLeft
            | Code::SuperRight
            | Code::Meta
    )
}

fn format_recorded_hotkey(
    code: iced::keyboard::key::Code,
    mods: iced::keyboard::Modifiers,
    idx: usize,
) -> Option<String> {
    use iced::keyboard::key::Code;
    let (name, allow_bare) = match code {
        Code::KeyA => ("A", false),
        Code::KeyB => ("B", false),
        Code::KeyC => ("C", false),
        Code::KeyD => ("D", false),
        Code::KeyE => ("E", false),
        Code::KeyF => ("F", false),
        Code::KeyG => ("G", false),
        Code::KeyH => ("H", false),
        Code::KeyI => ("I", false),
        Code::KeyJ => ("J", false),
        Code::KeyK => ("K", false),
        Code::KeyL => ("L", false),
        Code::KeyM => ("M", false),
        Code::KeyN => ("N", false),
        Code::KeyO => ("O", false),
        Code::KeyP => ("P", false),
        Code::KeyQ => ("Q", false),
        Code::KeyR => ("R", false),
        Code::KeyS => ("S", false),
        Code::KeyT => ("T", false),
        Code::KeyU => ("U", false),
        Code::KeyV => ("V", false),
        Code::KeyW => ("W", false),
        Code::KeyX => ("X", false),
        Code::KeyY => ("Y", false),
        Code::KeyZ => ("Z", false),
        Code::Digit0 | Code::Numpad0 => ("0", false),
        Code::Digit1 | Code::Numpad1 => ("1", false),
        Code::Digit2 | Code::Numpad2 => ("2", false),
        Code::Digit3 | Code::Numpad3 => ("3", false),
        Code::Digit4 | Code::Numpad4 => ("4", false),
        Code::Digit5 | Code::Numpad5 => ("5", false),
        Code::Digit6 | Code::Numpad6 => ("6", false),
        Code::Digit7 | Code::Numpad7 => ("7", false),
        Code::Digit8 | Code::Numpad8 => ("8", false),
        Code::Digit9 | Code::Numpad9 => ("9", false),
        Code::F1 => ("F1", true),
        Code::F2 => ("F2", true),
        Code::F3 => ("F3", true),
        Code::F4 => ("F4", true),
        Code::F5 => ("F5", true),
        Code::F6 => ("F6", true),
        Code::F7 => ("F7", true),
        Code::F8 => ("F8", true),
        Code::F9 => ("F9", true),
        Code::F10 => ("F10", true),
        Code::F11 => ("F11", true),
        Code::F12 => ("F12", true),
        Code::PrintScreen => ("PrintScreen", true),
        Code::Space => ("Space", false),
        Code::Tab => ("Tab", false),
        Code::Enter => ("Enter", false),
        Code::Backquote => ("`", false),
        Code::Minus => ("-", false),
        Code::Equal => ("=", false),
        Code::BracketLeft => ("[", false),
        Code::BracketRight => ("]", false),
        Code::Backslash => ("\\", false),
        Code::Semicolon => (";", false),
        Code::Quote => ("'", false),
        Code::Comma => (",", false),
        Code::Period => (".", false),
        Code::Slash => ("/", false),
        Code::Insert => ("Insert", true),
        Code::Home => ("Home", false),
        Code::End => ("End", false),
        Code::PageUp => ("PageUp", false),
        Code::PageDown => ("PageDown", false),
        _ => return None,
    };
    let mut parts = Vec::with_capacity(5);
    if mods.control() {
        parts.push("Ctrl");
    }
    if mods.alt() {
        parts.push("Alt");
    }
    if mods.shift() {
        parts.push("Shift");
    }
    if mods.logo() {
        parts.push("Win");
    }
    if parts.is_empty() && !allow_bare && idx != 3 {
        return None;
    }
    parts.push(name);
    Some(parts.join("+"))
}

fn optional(s: &str) -> Option<String> {
    (!s.trim().is_empty()).then(|| s.trim().into())
}

fn modify<K>(list: &mut Vec<Profile<K>>, default: &mut String, i: usize,
    op: Op) -> Result<()> {
    let id = list.get(i).ok_or("配置不存在")?.id.clone();
    match op {
        Op::Up if i > 0 => list.swap(i, i - 1),
        Op::Down if i + 1 < list.len() => list.swap(i, i + 1),
        Op::Default => *default = id,
        Op::Delete => {
            list.remove(i);
            if id == *default {
                *default =
                    list.first().map(|p| p.id.clone()).unwrap_or_default()
            }
        }
        _ => (),
    }
    Ok(())
}
fn upsert<K: Copy + std::fmt::Debug +
    PartialEq>(list: &mut Vec<Profile<K>>, default: &mut String, kinds: &[K],
    f: &Form, scope: &str, store: &mut dyn SecretStore) -> Result<()> {
    let name = f.name.trim();
    if name.is_empty() { return Err("请输入名称".into()) }
    let old = f.editing.as_deref();
    if old != Some(name) && list.iter().any(|p| p.id == name) {
        return Err("名称已存在".into())
    }
    let kind =
        *kinds.iter().find(|k|
                            format!("{k:?}") == f.kind).ok_or("请选择类型")?;
    let mut p = Profile::new(name, kind);
    p.endpoint = optional(&f.url);
    p.model = optional(&f.model);
    if f.kind == "OpenAiCompat" && (p.endpoint.is_none() || p.model.is_none()) {
        return Err("请填写 Base URL 和 Model".into());
    }
    if is_llm(&f.kind) && !f.prompt.is_empty() {
        let model = p.model.get_or_insert_with(String::new);
        model.push('\n');
        model.push_str(&f.prompt);
    }
    let index =
        old.map(|id|
                        list.iter().position(|p|
                                    p.id == id).ok_or("配置已删除")).transpose()?;
    let key = format!("{scope}/{name}");
    if !f.key.trim().is_empty() {
        if matches!(f.kind.as_str(),"YoudaoCloud"|"Baidu"|"Tencent"|"Aliyun")
                &&
                !f.key.split_once(':').is_some_and(|(a, b)|
                            !a.trim().is_empty() && !b.trim().is_empty()) {
            return Err("凭据应为 ID:Secret".into())
        }
        store.set(&key, f.key.trim())?;
    } else if !f.kind.ends_with("Free") && !f.kind.starts_with("Local") {
        let previous = index.map(|i| &list[i]);
        let compatible = previous.filter(|old| {
            old.provider == kind && (f.kind != "OpenAiCompat" || old.endpoint == p.endpoint)
        });
        match compatible {
            Some(old) if old.id == name => (),
            Some(old) => {
                let source = format!("{scope}/{}", old.id);
                if let Some(value) = store.get(&source)? {
                    store.set(&key, &value)?;
                } else if store.get(&key)?.is_some() {
                    return Err("该名称已有密钥，请重新输入或更换名称".into());
                }
            }
            None if store.get(&key)?.is_some() => {
                return Err("请重新输入密钥，避免将旧凭据发送给其他服务".into());
            }
            None => (),
        }
    }
    if default.is_empty() || old == Some(default.as_str()) {
        *default = name.into()
    }
    if let Some(i) = index { list[i] = p } else { list.push(p) }
    Ok(())
}

impl SettingsState {
    pub fn new(cfg: &AppConfig) -> Self {
        Self {
            page: 0,
            limit: cfg.general.history_limit.to_string(),
            pin_shadow_input: cfg.general.pin_shadow_color.clone(),
            pin_corner_input: cfg.general.pin_corner_radius.to_string(),
            pin_save_dir_input: cfg.general.pin_save_dir.clone(),
            custom_proxy_input: cfg.general.custom_proxy.clone(),
            auto: cfg.general.autostart,
            form: Form::default(),
            status: String::new(),
            history: HistoryStore::default(),
            query: String::new(),
            cleared: false,
            hotkeys_changed: false,
            recording_hotkey: None,
            local_ocr: scano_ocr::inspect_local_ocr(&scano_ocr::default_ocr_models_dir()),
            local_llm: scano_translate::inspect_local_llm(&scano_translate::default_llm_models_dir()),
            downloading_ocr: false,
        }
    }
    fn refresh_offline(&mut self) {
        self.local_ocr = scano_ocr::inspect_local_ocr(&scano_ocr::default_ocr_models_dir());
        self.local_llm = scano_translate::inspect_local_llm(&scano_translate::default_llm_models_dir());
    }
    fn reset(&mut self) {
        self.form = Form::default();
        let ocr = self.page == 3;
        self.form.select(if ocr { "YoudaoFree" } else { "DeepL" }.into(), ocr);
    }
    pub fn update(&mut self, event: Event, cfg: &mut Arc<AppConfig>,
        path: io::Result<PathBuf>) -> Task<Event> {
        match self.apply(event, cfg, path, &mut SystemSecretStore) {
            Ok(task) => task,
            Err(e) => {
                self.status = format!("操作失败：{e}");
                Task::none()
            }
        }
    }
    fn apply(&mut self, event: Event, cfg: &mut Arc<AppConfig>,
        path: io::Result<PathBuf>, store: &mut dyn SecretStore)
        -> Result<Task<Event>> {
        let ocr = self.page == 3;
        let f = &mut self.form;
        let mut c = (**cfg).clone();
        let mut save = false;
        let reset_after = matches!(event,Save|Import|Action(_,Op::Delete));
        c.general.autostart = self.auto;
        match event {
            Page(i) => {
                self.page = i;
                self.recording_hotkey = None;
                self.reset();
                self.status.clear();
                if i == 4 {
                    self.refresh_offline();
                } else if i == 5 {
                    self.history =
                        HistoryStore::load(HistoryStore::default_history_path()?)?
                }
            }
            Auto(on) => {
                self.status = "正在更新开机自启…".into();
                let exe = std::env::current_exe()?;
                return Ok(Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            autostart::set_autostart(on, &exe)
                                .map(|()| on)
                                .map_err(|e| e.to_string())
                        })
                        .await
                        .unwrap_or_else(|e| Err(e.to_string()))
                    },
                    AutoDone,
                ));
            }
            AutoSynced(on) => self.auto = on,
            AutoDone(Ok(on)) => {
                self.auto = on;
                c.general.autostart = on;
                save = true;
            }
            AutoDone(Err(e)) => self.status = format!("设置开机自启失败：{e}"),
            Limit(s) => self.limit = s,
            SaveLimit => {
                c.general.history_limit =
                    self.limit.trim().parse().map_err(|_|
                                "请输入非负整数")?;
                save = true
            }
            FontSize(sz) => {
                c.general.font_size = sz.clamp(14, 24);
                save = true;
                self.status = format!("字号已设为 {}px", c.general.font_size);
            }
            PinShadowPreset(hex) => {
                c.general.pin_shadow_color = hex.into();
                self.pin_shadow_input = hex.into();
                save = true;
                self.status = format!("贴图焦点阴影已设为 {hex}");
            }
            PinShadowInput(s) => self.pin_shadow_input = s,
            SavePinShadow => {
                let normalized = theme::normalize_hex_rgb(&self.pin_shadow_input)
                    .ok_or("请输入 6 位十六进制颜色，例如 #3B82F6")?;
                c.general.pin_shadow_color = normalized.clone();
                self.pin_shadow_input = normalized.clone();
                save = true;
                self.status = format!("贴图焦点阴影已设为 {normalized}");
            }
            PinCornerInput(s) => self.pin_corner_input = s,
            SavePinCorner => {
                let raw: u16 = self
                    .pin_corner_input
                    .trim()
                    .trim_end_matches("px")
                    .trim()
                    .parse()
                    .map_err(|_| "请输入 0–24 的整数像素值")?;
                let clamped = raw.min(24) as u8;
                c.general.pin_corner_radius = clamped;
                self.pin_corner_input = clamped.to_string();
                save = true;
                self.status = if clamped == 0 {
                    "贴图圆角已设为 0px".into()
                } else {
                    format!("贴图圆角已设为 {clamped}px")
                };
            }
            PinCornerStep(delta) => {
                let next = (c.general.pin_corner_radius as i16 + delta as i16).clamp(0, 24) as u8;
                c.general.pin_corner_radius = next;
                self.pin_corner_input = next.to_string();
                save = true;
                self.status = format!("贴图圆角已设为 {next}px");
            }
            PinSaveDirInput(s) => self.pin_save_dir_input = s,
            SavePinSaveDir => {
                let trimmed = self.pin_save_dir_input.trim().to_string();
                if !trimmed.is_empty() {
                    fs::create_dir_all(&trimmed).map_err(|e| format!("无法创建目录：{e}"))?;
                }
                c.general.pin_save_dir = trimmed.clone();
                self.pin_save_dir_input = trimmed.clone();
                save = true;
                self.status = if trimmed.is_empty() {
                    "贴图保存位置已恢复为默认图片目录".into()
                } else {
                    format!("贴图保存位置已设为 {trimmed}")
                };
            }
            ToggleSystemProxy(on) => {
                c.general.use_system_proxy = on;
                save = true;
                self.status = if on {
                    "已启用跟随系统代理".into()
                } else {
                    "已关闭系统代理（直连网络）".into()
                };
            }
            CustomProxyInput(s) => self.custom_proxy_input = s,
            SaveCustomProxy => {
                let trimmed = self.custom_proxy_input.trim().to_string();
                if !trimmed.is_empty() && reqwest::Proxy::all(&trimmed).is_err() {
                    return Err("代理地址格式无效，例如 http://127.0.0.1:7890 或 socks5://127.0.0.1:7890".into());
                }
                c.general.custom_proxy = trimmed.clone();
                self.custom_proxy_input = trimmed.clone();
                save = true;
                self.status = if trimmed.is_empty() {
                    "已清除自定义代理".into()
                } else {
                    format!("自定义代理已设为 {trimmed}")
                };
            }
            DragWindow | MinimizeWindow | MaximizeWindow | ShowWindowMenu | CloseWindow => {}
            Open(p) => {
                fs::create_dir_all(&p)?;
                desktop::open_path_in_system(&p)?;
                self.status = "已打开目录".into()
            }
            Export(redact) => {
                let content = c.export(store, redact)?;
                let mut opts = fs::OpenOptions::new();

                #[cfg(unix)]
                {
                    use std::os::unix::fs::OpenOptionsExt;
                    opts.mode(0o600);
                }
                use std::io::Write;
                let temp = backup().with_extension("toml.tmp");
                opts.create_new(true).write(true).open(&temp)?.write_all(content.as_bytes())?;
                fs::rename(temp, backup())?;
                self.status =
                    format!("已导出{}：{}",if
                        redact{"（脱敏）"}else{"（含明文 Key，请妥善保管）"},backup().display())
            }
            Import => {
                c =
                    AppConfig::import(&fs::read_to_string(backup())?, store,
                                false).map_err(|_|
                                "导入失败，请检查 TOML 格式和系统密钥环")?;
                self.limit = c.general.history_limit.to_string();
                self.pin_shadow_input = c.general.pin_shadow_color.clone();
                self.pin_corner_input = c.general.pin_corner_radius.to_string();
                self.pin_save_dir_input = c.general.pin_save_dir.clone();
                self.custom_proxy_input = c.general.custom_proxy.clone();
                self.recording_hotkey = None;
                self.hotkeys_changed = true;
                save = true
            }
            CopyCommand(s) => {
                self.status = "已复制命令".into();
                return Ok(iced::clipboard::write(s))
            }
            Portal => {
                self.status = "正在请求 Portal 全局快捷键…".into();
                return Ok(Task::perform(async {
                    match hotkeys::try_register_default_portal_shortcuts().await {
                        Ok(list) => format!("Portal 快捷键已注册：{}", list.join("、")),
                        Err(e) => format!("Portal 快捷键注册失败：{e}（建议使用 GNOME 自定义快捷键）"),
                    }
                }, Status));
            }
            AuthorizeScreenshot => {
                self.status = "正在请求 Wayland 截屏权限（请在系统弹窗点击允许）…".into();
                return Ok(Task::perform(async {
                    match scano_platform::capture::capture_screen().await {
                        Ok(_) => "Wayland 截屏权限已就绪（后续快捷键可静默截图）".into(),
                        Err(e) => format!("截屏授权失败：{e}"),
                    }
                }, Status));
            }
            StartRecordHotkey(idx) => {
                self.recording_hotkey = if self.recording_hotkey == Some(idx) {
                    None
                } else {
                    Some(idx)
                };
                if self.recording_hotkey.is_some() {
                    self.status = "请直接按下要绑定的快捷键（Esc 取消，Backspace 清除）".into();
                } else {
                    self.status = "已取消录制".into();
                }
            }
            ClearHotkey(idx) => {
                self.recording_hotkey = None;
                match idx {
                    0 => c.hotkeys.capture_translate.clear(),
                    1 => c.hotkeys.capture_ocr.clear(),
                    2 => c.hotkeys.text_popup.clear(),
                    3 => c.hotkeys.pin_overlay.clear(),
                    _ => return Err("未知快捷键".into()),
                }
                self.hotkeys_changed = true;
                save = true;
            }
            ResetHotkeys => {
                self.recording_hotkey = None;
                if cfg!(windows) {
                    c.hotkeys = HotkeyConfig::default();
                } else {
                    c.hotkeys.pin_overlay = HotkeyConfig::default().pin_overlay;
                }
                self.hotkeys_changed = true;
                save = true;
            }
            RefreshOffline => {
                self.refresh_offline();
                self.status = "离线模型状态已刷新".into();
            }
            DownloadOcr => {
                if !self.downloading_ocr {
                    self.downloading_ocr = true;
                    self.status = "正在下载离线 OCR 模型与 ONNX Runtime…".into();
                    let dir = scano_ocr::default_ocr_models_dir();
                    return Ok(Task::perform(
                        async move {
                            scano_ocr::download_local_ocr_assets(&dir)
                                .await
                                .map_err(|e| e.to_string())
                        },
                        OcrDownloaded,
                    ));
                }
            }
            OcrDownloaded(result) => {
                self.downloading_ocr = false;
                match result {
                    Ok(status) => {
                        self.local_ocr = status;
                        self.local_llm = scano_translate::inspect_local_llm(
                            &scano_translate::default_llm_models_dir(),
                        );
                        self.status = "离线 OCR 模型下载完成".into();
                    }
                    Err(e) => {
                        self.refresh_offline();
                        self.status = format!("离线 OCR 模型下载失败：{e}");
                    }
                }
            }
            ClearOcr => {
                if !self.downloading_ocr {
                    scano_ocr::clear_local_ocr_assets(&scano_ocr::default_ocr_models_dir())?;
                    self.refresh_offline();
                    self.status = "离线 OCR 模型已清理".into();
                }
            }
            AddLocalOcr => {
                if c.ocr_profiles.iter().any(|p| p.id == "local-oar" || p.provider == O::LocalOar) {
                    self.status = "本地 OCR 源已存在".into();
                } else {
                    c.ocr_profiles.push(Profile::new("local-oar", O::LocalOar));
                    save = true;
                }
            }
            AddLocalOllama => {
                if c.translate_profiles.iter().any(|p| p.id == "ollama") {
                    self.status = "本地 Ollama 源已存在".into();
                } else {
                    let mut p = Profile::new("ollama", T::LocalLlama);
                    p.endpoint = Some("http://127.0.0.1:11434".into());
                    p.model = Some("qwen2.5:3b".into());
                    c.translate_profiles.push(p);
                    save = true;
                }
            }
            AddManagedLlama => {
                if c.translate_profiles.iter().any(|p| p.id == "llama-managed") {
                    self.status = "托管 llama-server 源已存在".into();
                } else {
                    let mut p = Profile::new("llama-managed", T::LocalLlama);
                    p.endpoint = Some("managed".into());
                    p.model = self
                        .local_llm
                        .gguf_models
                        .first()
                        .and_then(|path| path.file_name())
                        .map(|name| name.to_string_lossy().into_owned());
                    c.translate_profiles.push(p);
                    save = true;
                }
            }
            AddQuickFree(id, kind) => {
                let kind_name = format!("{kind:?}");
                let label = translate_provider_label(&kind_name);
                if c.translate_profiles
                    .iter()
                    .any(|p| p.provider == kind)
                {
                    self.status = format!("{label} 已添加");
                } else {
                    let mut name = id.to_owned();
                    let mut suffix = 2;
                    while c.translate_profiles.iter().any(|p| p.id == name) {
                        name = format!("{id}-{suffix}");
                        suffix += 1;
                    }
                    c.translate_profiles.push(Profile::new(&name, kind));
                    if c.screenshot_default_id.is_empty() {
                        c.screenshot_default_id = name;
                    }
                    save = true;
                }
            }
            Search(s) => self.query = s,
            Clear => {
                HistoryStore::default().save(HistoryStore::default_history_path()?)?;
                self.history.clear();
                self.cleared = true;
                self.status = "历史已清空".into()
            }
            Status(s) => self.status = s,
            New => {
                let llm = f.is_llm;
                self.reset();
                if llm {
                    self.form.select("OpenAiCompat".into(), false);
                }
            }
            TranslateCategory(llm) => {
                if llm != f.is_llm {
                    f.select(if llm { "OpenAiCompat" } else { "DeepL" }.into(), false);
                }
            }
            Provider(k) => f.select(k, ocr),
            Input(field, s) =>
                *match field {
                            Field::Name => &mut f.name,
                            Field::Url => &mut f.url,
                            Field::Model => &mut f.model,
                            Field::Prompt => &mut f.prompt,
                            Field::Key => &mut f.key,
                        } = s,
            Action(i, Op::Edit) => {
                let (name, kind, url, model, prompt) =
                    if ocr {
                        let p = &c.ocr_profiles[i];
                        (p.id.clone(), format!("{:?}",p.provider),
                            p.endpoint.clone(), p.model.clone(), String::new())
                    } else {
                        let (p, prompt) = split_prompt(&c.translate_profiles[i]);
                        (p.id, format!("{:?}",p.provider), p.endpoint, p.model,
                            prompt)
                    };
                *f =
                    Form {
                        is_llm: is_llm(&kind),
                        editing: Some(name.clone()),
                        name,
                        kind: kind.clone(),
                        url: url.unwrap_or_default(),
                        model: model.unwrap_or_default(),
                        prompt: if is_llm(&kind) && prompt.is_empty() {
                            scano_translate::DEFAULT_LLM_PROMPT.into()
                        } else {
                            prompt
                        },
                        key: String::new(),
                    };
            }
            Action(i, Op::Probe) => {
                let (p, _) = split_prompt(&c.translate_profiles[i]);
                if p.provider == T::YoudaoFree {
                    self.status = "有道免 Key 为截图一体化专用，无需单独测速，请直接截图测试（0ms 二次翻译）。".into();
                    return Ok(Task::none());
                }
                self.status = format!("正在测试 {}…",p.id);
                return Ok(Task::perform(async move
                                {
                                let profile = p.clone();
                                let key =
                                    tokio::task::spawn_blocking(move ||
                                                crate::pipeline::secret(&profile)).await;
                                match key {
                                    Ok(Ok(key)) =>
                                        match scano_translate::probe_profile(&p,
                                                    key.as_deref()).await {
                                            Ok(ms) => format!("{} · {ms} ms",p.id),
                                            Err(e) => format!("{} 测试失败：{e}",p.id),
                                        },
                                    _ => "读取密钥环失败".into(),
                                }
                            }, Status))
            }
            Action(i, op) => {
                if ocr {
                    modify(&mut c.ocr_profiles, &mut c.default_ocr_id, i, op)?
                } else {
                    let id = c.translate_profiles[i].id.clone();
                    match op {
                        Op::Popup => {
                            c.popup_enabled_ids = vec![id];
                        }
                        Op::Delete => {
                            c.popup_enabled_ids.retain(|v| v != &id);
                        }
                        _ => {}
                    }
                    modify(&mut c.translate_profiles,
                            &mut c.screenshot_default_id, i, op)?;
                    if matches!(op, Op::Delete) && c.popup_enabled_ids.is_empty() {
                        if let Some(first) = c
                            .translate_profiles
                            .iter()
                            .find(|p| p.provider != T::YoudaoFree)
                        {
                            c.popup_enabled_ids.push(first.id.clone());
                        }
                    }
                }
                save = true
            }
            Save => {
                if ocr {
                    upsert(&mut c.ocr_profiles, &mut c.default_ocr_id, &OCR, f,
                            "ocr", store)?
                } else {
                    upsert(&mut c.translate_profiles,
                            &mut c.screenshot_default_id, &TRANS, f, "translate",
                            store)?;
                    for id in &mut c.popup_enabled_ids {
                        if Some(&*id) == f.editing.as_ref() {
                            *id = f.name.trim().into()
                        }
                    }
                }
                save = true
            }
        }
        if save {
            let path = path?;

            let on = c.general.autostart;
            if on != self.auto {
                autostart::set_autostart(on, &std::env::current_exe()?)?
            }
            if let Err(e) = c.save(path) {
                if on != self.auto {
                    autostart::set_autostart(self.auto,
                            &std::env::current_exe()?)?
                }
                return Err(e.into())
            }
            self.auto = on;
            *cfg = Arc::new(c);
            if reset_after { self.reset() }
            self.status = "配置已保存并生效".into()
        }
        Ok(Task::none())
    }
    #[allow(dead_code)]
    pub fn set_status(&mut self, msg: String) {
        self.status = msg;
    }
    pub fn is_recording_hotkey(&self) -> bool {
        self.recording_hotkey.is_some()
    }
    pub fn record_hotkey(
        &mut self,
        physical: iced::keyboard::key::Physical,
        mods: iced::keyboard::Modifiers,
        cfg: &mut Arc<AppConfig>,
        path: io::Result<PathBuf>,
    ) {
        use iced::keyboard::key::{Code, Physical};
        let Some(idx) = self.recording_hotkey else {
            return;
        };
        let Physical::Code(code) = physical else {
            return;
        };
        match code {
            Code::Escape => {
                self.recording_hotkey = None;
                self.status = "已取消快捷键录制".into();
                return;
            }
            Code::Backspace | Code::Delete if mods.is_empty() => {
                let _ = self.update(ClearHotkey(idx), cfg, path);
                return;
            }
            _ => {}
        }
        let Some(formatted) = format_recorded_hotkey(code, mods, idx) else {
            if !is_modifier_code(code) {
                self.status = if idx == 3 {
                    "不支持该按键，请尝试 T、P、Enter 或组合键"
                } else {
                    "请搭配 Ctrl / Alt / Shift / Win 组合键，或直接使用 F1–F12"
                }.into();
            }
            return;
        };
        self.recording_hotkey = None;
        let mut c = (**cfg).clone();
        let label = match idx {
            0 => {
                c.hotkeys.capture_translate = formatted.clone();
                "截图翻译"
            }
            1 => {
                c.hotkeys.capture_ocr = formatted.clone();
                "截图 OCR"
            }
            2 => {
                c.hotkeys.text_popup = formatted.clone();
                "文本浮窗"
            }
            3 => {
                c.hotkeys.pin_overlay = formatted.clone();
                "翻译完贴图"
            }
            _ => return,
        };
        match path.and_then(|p| c.save(p)) {
            Ok(()) => {
                *cfg = Arc::new(c);
                self.hotkeys_changed = true;
                self.status = format!("已将「{label}」快捷键设为 {formatted}");
            }
            Err(e) => {
                self.status = format!("保存快捷键失败：{e}");
            }
        }
    }
    pub fn view<'a>(&'a self, c: &'a AppConfig) -> Element<'a, Event> {
        let card_wrap = |content: Element<'a, Event>| {
            container(content)
                .width(Fill)
                .padding(16)
                .style(theme::card)
        };
        let badge = |label: String, style: fn(&iced::Theme) -> container::Style| {
            container(text(label).size(12))
                .padding(Padding::from([2, 8]))
                .style(style)
        };
        let h_divider = || rule::horizontal(1).style(theme::rule_divider);

        let mut nav_items = column![].spacing(4).width(Fill);
        for (i, label) in PAGES.iter().enumerate() {
            let active = self.page == i;
            nav_items = nav_items.push(
                button(text(*label).size(14))
                    .width(Fill)
                    .padding(Padding::from([8, 12]))
                    .style(theme::btn_nav(active))
                    .on_press(Page(i)),
            );
        }

        let sidebar = container(
            column![
                row![
                    text("Scano")
                        .size(theme::BRAND_LARGE_SIZE)
                        .font(theme::ui_semibold())
                        .color(theme::INK),
                    badge(format!("v{}", env!("CARGO_PKG_VERSION")), theme::badge_neutral),
                ]
                .spacing(8)
                .align_y(Center),
                nav_items,
            ]
            .spacing(16)
            .width(Fill),
        )
        .width(196)
        .height(Fill)
        .padding(Padding {
            top: 20.0,
            right: 14.0,
            bottom: 20.0,
            left: 16.0,
        })
        .style(theme::sidebar);

        let v_divider = container(text("")).width(1).height(Fill).style(theme::v_divider_fade);

        let path = AppConfig::default_path().unwrap_or_default();
        let mut body = column![].spacing(12).width(Fill).padding(Padding {
            top: 0.0,
            right: 8.0,
            bottom: 8.0,
            left: 0.0,
        });

        match self.page {
            0 => {
                let behavior_card = card_wrap(
                    column![
                        section_title("基础与阅读"),
                        checkbox(self.auto)
                            .label("开机自动启动")
                            .style(theme::checkbox)
                            .on_toggle(Auto),
                        h_divider(),
                        row![
                            column![
                                text("正文字号").size(14).color(theme::TEXT_PRIMARY),
                                text("主翻译窗口与截图识字的阅读字号")
                                    .size(12)
                                    .color(theme::TEXT_MUTED),
                            ]
                            .spacing(2)
                            .width(Fill),
                            [
                                ("小", 15u8),
                                ("标准", 18u8),
                                ("大", 21u8),
                                ("特大", 24u8),
                            ]
                            .into_iter()
                            .fold(row![].spacing(6), |r, (lbl, sz)| {
                                let active = c.general.font_size == sz;
                                r.push(
                                    button(text(lbl).size(12.5))
                                        .padding(Padding::from([6, 12]))
                                        .style(if active {
                                            theme::btn_primary
                                        } else {
                                            theme::btn_secondary
                                        })
                                        .on_press(FontSize(sz)),
                                )
                            }),
                        ]
                        .spacing(8)
                        .align_y(Center),
                        h_divider(),
                        row![
                            column![
                                text("历史记录上限").size(14).color(theme::TEXT_PRIMARY),
                                text("主翻译窗口保留的最大历史条数")
                                    .size(12)
                                    .color(theme::TEXT_MUTED),
                            ]
                            .spacing(2)
                            .width(Fill),
                            text_input("200", &self.limit)
                                .style(theme::input)
                                .padding(Padding::from([6, 10]))
                                .on_input(Limit)
                                .width(92),
                            button(text("保存").size(12.5))
                                .padding(Padding::from([6, 14]))
                                .style(theme::btn_secondary)
                                .on_press(SaveLimit),
                        ]
                        .spacing(8)
                        .align_y(Center),
                    ]
                    .spacing(12)
                    .into(),
                );

                let pin_presets: [(&str, &str); 6] = [
                    ("深蓝", "#1D4ED8"),
                    ("深青", "#0E7490"),
                    ("深紫", "#6D28D9"),
                    ("深橙", "#C2410C"),
                    ("深绿", "#15803D"),
                    ("墨灰", "#1F1E1B"),
                ];
                let active_hex = theme::normalize_hex_rgb(&c.general.pin_shadow_color)
                    .unwrap_or_else(|| "#1D4ED8".into());
                let swatches = pin_presets.into_iter().fold(row![].spacing(8).align_y(Center), |r, (_name, hex)| {
                    let (cr, cg, cb) = theme::parse_hex_rgb(hex).unwrap_or((0x1D, 0x4E, 0xD8));
                    let selected = active_hex.eq_ignore_ascii_case(hex);
                    r.push(
                        button(Space::new().width(18).height(18))
                            .padding(0)
                            .style(move |_, status| {
                                let hovered = matches!(status, button::Status::Hovered);
                                button::Style {
                                    background: Some(iced::Background::Color(theme::rgba(cr, cg, cb, 1.0))),
                                    border: iced::Border {
                                        color: if selected {
                                            theme::INK
                                        } else if hovered {
                                            theme::SECONDARY
                                        } else {
                                            theme::rgba(0, 0, 0, 0.18)
                                        },
                                        width: if selected { 2.2 } else { 1.0 },
                                        radius: 9.0.into(),
                                    },
                                    ..Default::default()
                                }
                            })
                            .on_press(PinShadowPreset(hex)),
                    )
                });

                let pin_card = card_wrap(
                    column![
                        section_title("贴图外观"),
                        row![
                            column![
                                text("焦点阴影颜色").size(14).color(theme::TEXT_PRIMARY),
                                text("获得焦点时的阴影色，失去焦点自动显示灰色")
                                    .size(12)
                                    .color(theme::TEXT_MUTED),
                            ]
                            .spacing(2)
                            .width(Fill),
                            swatches,
                            text_input("#1D4ED8", &self.pin_shadow_input)
                                .style(theme::input)
                                .padding(Padding::from([5, 8]))
                                .on_input(PinShadowInput)
                                .width(92),
                            button(text("应用").size(12.5))
                                .padding(Padding::from([6, 12]))
                                .style(theme::btn_secondary)
                                .on_press(SavePinShadow),
                        ]
                        .spacing(8)
                        .align_y(Center),
                        h_divider(),
                        row![
                            column![
                                text("贴图圆角").size(14).color(theme::TEXT_PRIMARY),
                                text("范围 0–24 px，同步作用于贴图画面与阴影")
                                    .size(12)
                                    .color(theme::TEXT_MUTED),
                            ]
                            .spacing(2)
                            .width(Fill),
                            button(text("-").size(14))
                                .padding(Padding::from([4, 10]))
                                .style(theme::btn_secondary)
                                .on_press(PinCornerStep(-2)),
                            text_input("8", &self.pin_corner_input)
                                .style(theme::input)
                                .padding(Padding::from([5, 8]))
                                .on_input(PinCornerInput)
                                .width(56),
                            text("px").size(13).color(theme::TEXT_MUTED),
                            button(text("+").size(14))
                                .padding(Padding::from([4, 10]))
                                .style(theme::btn_secondary)
                                .on_press(PinCornerStep(2)),
                            button(text("应用").size(12.5))
                                .padding(Padding::from([6, 12]))
                                .style(theme::btn_secondary)
                                .on_press(SavePinCorner),
                        ]
                        .spacing(6)
                        .align_y(Center),
                        h_divider(),
                        row![
                            column![
                                text("贴图保存位置").size(14).color(theme::TEXT_PRIMARY),
                                text("留空则保存到系统图片目录")
                                    .size(12)
                                    .color(theme::TEXT_MUTED),
                            ]
                            .spacing(2)
                            .width(Fill),
                            text_input(
                                &crate::pin::default_save_dir().display().to_string(),
                                &self.pin_save_dir_input,
                            )
                            .style(theme::input)
                            .padding(Padding::from([6, 10]))
                            .on_input(PinSaveDirInput)
                            .width(210),
                            button(text("打开").size(12.5))
                                .padding(Padding::from([6, 10]))
                                .style(theme::btn_ghost)
                                .on_press(Open(if c.general.pin_save_dir.trim().is_empty() {
                                    crate::pin::default_save_dir()
                                } else {
                                    PathBuf::from(c.general.pin_save_dir.trim())
                                })),
                            button(text("应用").size(12.5))
                                .padding(Padding::from([6, 12]))
                                .style(theme::btn_secondary)
                                .on_press(SavePinSaveDir),
                        ]
                        .spacing(6)
                        .align_y(Center),
                    ]
                    .spacing(12)
                    .into(),
                );

                let network_card = card_wrap(
                    column![
                        section_title("网络代理"),
                        checkbox(c.general.use_system_proxy)
                            .label("跟随系统代理（访问 Google 等海外源时建议开启）")
                            .style(theme::checkbox)
                            .on_toggle(ToggleSystemProxy),
                        h_divider(),
                        row![
                            column![
                                text("自定义代理").size(14).color(theme::TEXT_PRIMARY),
                                text("留空则按系统代理开关；支持 http:// 与 socks5://")
                                    .size(12)
                                    .color(theme::TEXT_MUTED),
                            ]
                            .spacing(2)
                            .width(Fill),
                            text_input("http://127.0.0.1:7890", &self.custom_proxy_input)
                                .style(theme::input)
                                .padding(Padding::from([6, 10]))
                                .on_input(CustomProxyInput)
                                .width(200),
                            button(text("应用").size(12.5))
                                .padding(Padding::from([6, 12]))
                                .style(theme::btn_secondary)
                                .on_press(SaveCustomProxy),
                        ]
                        .spacing(8)
                        .align_y(Center),
                    ]
                    .spacing(12)
                    .into(),
                );

                let config_dir: PathBuf = path.parent().unwrap_or(&path).into();
                let backup_card = card_wrap(
                    column![
                        section_title("配置与备份"),
                        container(
                            row![
                                column![
                                    text("当前配置文件").size(12).color(theme::TEXT_MUTED),
                                    text(path.display().to_string())
                                        .size(13)
                                        .font(Font::MONOSPACE)
                                        .color(theme::TEXT_SECONDARY),
                                ]
                                .spacing(2)
                                .width(Fill),
                                button(text("打开目录").size(12.5))
                                    .padding(Padding::from([6, 12]))
                                    .style(theme::btn_secondary)
                                    .on_press(Open(config_dir)),
                            ]
                            .spacing(8)
                            .align_y(Center),
                        )
                        .width(Fill)
                        .padding(12)
                        .style(theme::card_muted),
                        text(format!("备份路径：{}", backup().display()))
                            .size(12.5)
                            .color(theme::TEXT_MUTED),
                        row![
                            button(text("导出配置（脱敏）").size(12.5))
                                .padding(Padding::from([7, 14]))
                                .style(theme::btn_primary)
                                .on_press(Export(true)),
                            button(text("导出（含明文 Key）").size(12.5))
                                .padding(Padding::from([7, 14]))
                                .style(theme::btn_secondary)
                                .on_press(Export(false)),
                            button(text("导入配置").size(12.5))
                                .padding(Padding::from([7, 14]))
                                .style(theme::btn_secondary)
                                .on_press(Import),
                        ]
                        .spacing(8)
                        .wrap(),
                    ]
                    .spacing(12)
                    .into(),
                );

                body = body
                    .push(behavior_card)
                    .push(h_divider())
                    .push(pin_card)
                    .push(h_divider())
                    .push(network_card)
                    .push(h_divider())
                    .push(backup_card);
            }
            1 => {
                let mut rows = column![
                    row![
                        section_title("快捷键设置").width(Fill),
                        button(text("恢复默认").size(12.5))
                            .padding(Padding::from([5, 12]))
                            .style(theme::btn_secondary)
                            .on_press(ResetHotkeys),
                    ]
                    .align_y(Center),
                    text("翻译后贴图支持单键或组合键；全局快捷键需搭配 Ctrl / Alt / Shift / Win 或 F1–F12")
                        .size(12)
                        .color(theme::TEXT_MUTED),
                ]
                .spacing(12);

                for (idx, (label, value)) in [
                    ("截图翻译", c.hotkeys.capture_translate.as_str()),
                    ("截图识字", c.hotkeys.capture_ocr.as_str()),
                    ("文本翻译窗口", c.hotkeys.text_popup.as_str()),
                    ("翻译后贴图", c.hotkeys.pin_overlay.as_str()),
                ]
                .into_iter()
                .enumerate()
                .skip(if cfg!(windows) { 0 } else { 3 })
                {
                    let recording = self.recording_hotkey == Some(idx);
                    let display = if recording {
                        "请按下快捷键…（Esc 取消）"
                    } else if value.is_empty() {
                        "未设置（点击录制）"
                    } else {
                        value
                    };
                    let rec_btn = button(
                        text(display)
                            .size(13)
                            .color(if recording {
                                iced::Color::WHITE
                            } else if value.is_empty() {
                                theme::TEXT_MUTED
                            } else {
                                theme::TEXT_PRIMARY
                            }),
                    )
                    .width(220)
                    .padding(Padding::from([7, 12]))
                    .style(if recording {
                        theme::btn_primary
                    } else {
                        theme::btn_secondary
                    })
                    .on_press(StartRecordHotkey(idx));

                    let mut line = row![
                        text(label).size(14).width(108).color(theme::TEXT_PRIMARY),
                        rec_btn,
                    ]
                    .spacing(10)
                    .align_y(Center);

                    if !value.is_empty() {
                        line = line.push(
                            button(text("清除").size(12))
                                .padding(Padding::from([5, 10]))
                                .style(theme::btn_ghost)
                                .on_press(ClearHotkey(idx)),
                        );
                    }
                    rows = rows.push(line);
                }

                body = body.push(card_wrap(rows.into()));
                #[cfg(not(windows))]
                {
                    let mut cmd_list = column![
                        text("GNOME 自定义快捷键命令")
                            .size(15)
                            .color(theme::TEXT_PRIMARY),
                        text("在系统设置 → 键盘 → 自定义快捷键中绑定以下命令")
                            .size(12)
                            .color(theme::TEXT_MUTED),
                    ]
                    .spacing(10);

                    for (((_, cmd), key), label) in hotkeys::recommended_linux_commands()
                        .into_iter()
                        .zip([
                            &c.hotkeys.capture_translate,
                            &c.hotkeys.capture_ocr,
                            &c.hotkeys.text_popup,
                        ])
                        .zip(["截图翻译", "截图 OCR", "文本浮窗"])
                    {
                        let key_label = if key.is_empty() {
                            "未设置".to_string()
                        } else {
                            key.clone()
                        };
                        cmd_list = cmd_list.push(
                            row![
                                text(label).size(14).width(76).color(theme::TEXT_PRIMARY),
                                badge(key_label, theme::badge_neutral),
                                container(
                                    text(cmd)
                                        .size(13)
                                        .font(Font::MONOSPACE)
                                        .color(theme::TEXT_SECONDARY),
                                )
                                .width(Fill)
                                .padding(Padding::from([6, 10]))
                                .style(theme::card_muted),
                                button(text("复制").size(13))
                                    .padding(Padding::from([6, 12]))
                                    .style(theme::btn_secondary)
                                    .on_press(CopyCommand(cmd.into())),
                            ]
                            .spacing(8)
                            .align_y(Center),
                        );
                    }

                    let portal_card = card_wrap(
                        column![
                            text("Wayland 权限与 Portal")
                                .size(15)
                                .color(theme::TEXT_PRIMARY),
                            row![
                                button(text("授权 Wayland 截屏权限").size(13))
                                    .padding(Padding::from([8, 14]))
                                    .style(theme::btn_primary)
                                    .on_press(AuthorizeScreenshot),
                                button(text("尝试注册 Portal 快捷键").size(13))
                                    .padding(Padding::from([8, 14]))
                                    .style(theme::btn_secondary)
                                    .on_press(Portal),
                            ]
                            .spacing(8)
                            .wrap(),
                            text("提示：从应用菜单打开 Scano 并点击「授权 Wayland 截屏权限」一次后，未开终端时直接按快捷键也可静默截图。")
                                .size(12)
                                .color(theme::TEXT_SECONDARY),
                        ]
                        .spacing(12)
                        .into(),
                    );

                    body = body.push(card_wrap(cmd_list.into())).push(portal_card);
                }
            }
            2 | 3 => {
                let ocr = self.page == 3;

                let items: Vec<_> = if ocr {
                    c.ocr_profiles
                        .iter()
                        .enumerate()
                        .map(|(i, p)| (i, &p.id, format!("{:?}", p.provider), p.id == c.default_ocr_id))
                        .collect()
                } else {
                    c.translate_profiles
                        .iter()
                        .enumerate()
                        .map(|(i, p)| {
                            (
                                i,
                                &p.id,
                                format!("{:?}", p.provider),
                                p.id == c.screenshot_default_id,
                            )
                        })
                        .collect()
                };

                let mut list_col = column![
                    row![
                        section_title(if ocr { "已启用识别引擎" } else { "已启用翻译源" })
                            .width(Fill),
                        badge(format!("{} 项", items.len()), theme::badge_neutral),
                    ]
                    .align_y(Center),
                    text(if ocr {
                        "优先使用默认引擎，失败后按列表顺序自动回落"
                    } else {
                        "截图翻译与主窗口默认源可分别指定，失败后按列表顺序自动回落"
                    })
                    .size(12)
                    .color(theme::TEXT_MUTED),
                ]
                .spacing(10)
                .width(Fill);

                for (i, name, kind, default) in items {
                    let builtin = !ocr && BUILTIN_FREE_TRANSLATORS.iter()
                        .any(|&(_, k)| k == c.translate_profiles[i].provider);
                    let popup_allowed = !ocr && kind != "YoudaoFree";
                    let is_popup_default = popup_allowed
                        && c.popup_enabled_ids.first().map(String::as_str) == Some(name.as_str());
                    let (title, subtitle) = profile_display_title(name, &kind, ocr);
                    let mut row1 = row![
                        text(title).size(14).color(theme::TEXT_PRIMARY),
                    ]
                    .spacing(8)
                    .align_y(Center)
                    .width(Fill);
                    if let Some(sub) = subtitle {
                        row1 = row1.push(text(sub).size(12).color(theme::TEXT_MUTED));
                    }
                    if default {
                        row1 = row1.push(badge(
                            if ocr { "默认".into() } else { "截图默认".into() },
                            theme::badge_accent,
                        ));
                    }
                    if is_popup_default {
                        row1 = row1.push(badge("主窗默认".into(), theme::badge_neutral));
                    }
                    row1 = row1.push(Space::new().width(Fill));
                    if !ocr {
                        row1 = row1.push(
                            button(text("测试连通").size(12))
                                .padding(Padding::from([4, 10]))
                                .style(theme::btn_secondary)
                                .on_press(Action(i, Op::Probe)),
                        );
                    }

                    let default_btn_label = if ocr {
                        if default { "当前默认" } else { "设为默认" }
                    } else if default {
                        "当前截图默认"
                    } else {
                        "设截图默认"
                    };
                    let mut left_ops = row![
                        button(text(default_btn_label).size(12))
                            .padding(Padding::from([4, 8]))
                            .style(theme::btn_secondary)
                            .on_press_maybe((!default).then_some(Action(i, Op::Default))),
                    ]
                    .spacing(6)
                    .align_y(Center);
                    if popup_allowed {
                        left_ops = left_ops.push(
                            button(text(if is_popup_default { "当前主窗默认" } else { "设主窗默认" }).size(12))
                                .padding(Padding::from([4, 8]))
                                .style(theme::btn_secondary)
                                .on_press_maybe((!is_popup_default).then_some(Action(i, Op::Popup))),
                        );
                    }

                    let actions = row![
                        button(text("上移").size(12))
                            .padding(Padding::from([4, 8]))
                            .style(theme::btn_ghost)
                            .on_press(Action(i, Op::Up)),
                        button(text("下移").size(12))
                            .padding(Padding::from([4, 8]))
                            .style(theme::btn_ghost)
                            .on_press(Action(i, Op::Down)),
                        button(text("编辑").size(12))
                            .padding(Padding::from([4, 8]))
                            .style(theme::btn_secondary)
                            .on_press(Action(i, Op::Edit)),
                        button(text(if builtin { "停用" } else { "删除" }).size(12))
                            .padding(Padding::from([4, 8]))
                            .style(theme::btn_danger)
                            .on_press(Action(i, Op::Delete)),
                    ]
                    .spacing(4)
                    .align_y(Center);

                    let row2 = row![left_ops, Space::new().width(Fill), actions]
                        .spacing(8)
                        .align_y(Center)
                        .width(Fill);

                    let item_col = column![row1, row2].spacing(8).width(Fill);

                    list_col = list_col.push(
                        container(item_col)
                            .width(Fill)
                            .padding(Padding::from([10, 12]))
                            .style(theme::card_muted),
                    );
                }

                body = body.push(card_wrap(list_col.into()));
                if !ocr {
                    let mut disabled = column![
                        section_title("未启用的内置源"),
                        text("以下内置服务无需配置 API Key，可随时一键启用")
                            .size(12)
                            .color(theme::TEXT_MUTED),
                    ]
                    .spacing(8);
                    let mut any_disabled = false;
                    for (id, kind) in BUILTIN_FREE_TRANSLATORS {
                        if c.translate_profiles.iter().any(|p| p.provider == kind) {
                            continue;
                        }
                        if any_disabled {
                            disabled = disabled.push(h_divider());
                        }
                        any_disabled = true;
                        let clean = translate_provider_label(&format!("{kind:?}"))
                            .trim_end_matches(" (免 Key)")
                            .to_owned();
                        disabled = disabled.push(row![
                            text(clean).size(13.5).color(theme::TEXT_PRIMARY).width(Fill),
                            button(text("启用").size(12))
                                .padding(Padding::from([4, 12]))
                                .style(theme::btn_secondary)
                                .on_press(AddQuickFree(id, kind)),
                        ].align_y(Center));
                    }
                    if any_disabled {
                        body = body.push(h_divider()).push(card_wrap(disabled.into()));
                    }
                }

                let f = &self.form;
                let kinds: Vec<ProviderOption> = if ocr {
                    OCR.iter().map(|k| ProviderOption(format!("{k:?}"), true)).collect()
                } else {
                    let providers: &[T] = if f.is_llm { &LLM } else { &TRADITIONAL };
                    providers.iter().map(|k| ProviderOption(format!("{k:?}"), false)).collect()
                };
                let selected_kind = Some(ProviderOption(f.kind.clone(), ocr));

                let mut form_col = column![
                    row![
                        section_title(if f.editing.is_some() {
                            if ocr { "编辑识别引擎" } else { "编辑翻译服务" }
                        } else if ocr {
                            "添加识别引擎"
                        } else {
                            "添加自定义翻译服务"
                        })
                        .width(Fill),
                        button(text("重置表单").size(12))
                            .padding(Padding::from([5, 10]))
                            .style(theme::btn_ghost)
                            .on_press(New),
                    ]
                    .align_y(Center),
                ]
                .spacing(12)
                .width(Fill);

                if !ocr {
                    let category = |label: &'static str, llm| {
                        button(text(label).size(12.5))
                            .padding(Padding::from([6, 12]))
                            .style(if f.is_llm == llm { theme::btn_primary } else { theme::btn_secondary })
                            .on_press(TranslateCategory(llm))
                    };
                    form_col = form_col.push(row![
                        category("传统翻译 API", false),
                        category("大模型 (LLM)", true),
                    ].spacing(8));
                }
                form_col = form_col.push(
                    row![
                        column![
                            text("显示名称").size(12).color(theme::TEXT_MUTED),
                            text_input("例如：DeepL / OpenAI", &f.name)
                                .style(theme::input)
                                .padding(Padding::from([7, 10]))
                                .on_input(|s| Input(Field::Name, s))
                                .width(Fill),
                        ]
                        .spacing(4)
                        .width(Fill),
                        column![
                            text("服务类型").size(12).color(theme::TEXT_MUTED),
                            pick_list(kinds, selected_kind, |opt| Provider(opt.0))
                                .style(theme::pick_list)
                                .menu_style(theme::menu)
                                .padding(Padding::from([7, 10]))
                                .width(240),
                        ]
                        .spacing(4),
                    ]
                    .spacing(10)
                    .align_y(Center),
                );

                if !ocr && f.is_llm {
                    form_col = form_col
                        .push(
                            row![
                                column![
                                    text("接口地址 (Base URL)").size(12).color(theme::TEXT_MUTED),
                                    text_input("https://api.openai.com/v1", &f.url)
                                        .style(theme::input)
                                        .padding(Padding::from([7, 10]))
                                        .on_input(|s| Input(Field::Url, s))
                                        .width(Fill),
                                ]
                                .spacing(4)
                                .width(Fill),
                                column![
                                    text("模型名称 (Model)").size(12).color(theme::TEXT_MUTED),
                                    text_input("例如：gpt-4o-mini / qwen2.5:3b", &f.model)
                                        .style(theme::input)
                                        .padding(Padding::from([7, 10]))
                                        .on_input(|s| Input(Field::Model, s))
                                        .width(Fill),
                                ]
                                .spacing(4)
                                .width(Fill),
                            ]
                            .spacing(10),
                        )
                        .push(
                            column![
                                text("系统提示词（支持 {from} / {to} 占位符）")
                                    .size(12)
                                    .color(theme::TEXT_MUTED),
                                text_input("留空使用默认提示词", &f.prompt)
                                    .style(theme::input)
                                    .padding(Padding::from([7, 10]))
                                    .on_input(|s| Input(Field::Prompt, s)),
                            ]
                            .spacing(4),
                        );
                }

                let needs_key = !f.kind.ends_with("Free") && !f.kind.starts_with("Local");
                if needs_key {
                    form_col = form_col.push(
                        column![
                            text("API 密钥（双凭据填 ID:Secret，编辑时留空保留原密钥）")
                                .size(12)
                                .color(theme::TEXT_MUTED),
                            text_input("请输入密钥", &f.key)
                                .style(theme::input)
                                .padding(Padding::from([7, 10]))
                                .secure(true)
                                .on_input(|s| Input(Field::Key, s)),
                        ]
                        .spacing(4),
                    );
                }
                form_col = form_col.push(row![
                    button(text("保存配置").size(13))
                        .padding(Padding::from([8, 18]))
                        .style(theme::btn_primary)
                        .on_press(Save),
                ]);

                body = body.push(h_divider()).push(card_wrap(form_col.into()));
            }
            4 => {
                let dir = data().join("models");
                let ocr_badge = if self.local_ocr.ready {
                    badge(
                        format!(
                            "已就绪 · {:.1} MB",
                            self.local_ocr.total_bytes as f64 / (1024.0 * 1024.0)
                        ),
                        theme::badge_success,
                    )
                } else {
                    badge("未就绪".into(), theme::badge_warn)
                };

                let mut ocr_meta = column![].spacing(6);
                if !self.local_ocr.ready {
                    let mut missing = Vec::new();
                    if !self.local_ocr.has_det {
                        missing.push("det.onnx");
                    }
                    if !self.local_ocr.has_rec {
                        missing.push("rec.onnx");
                    }
                    if !self.local_ocr.has_dict {
                        missing.push("dict.txt");
                    }
                    if self.local_ocr.dylib_path.is_none() {
                        missing.push(if cfg!(windows) {
                            "onnxruntime.dll"
                        } else {
                            "libonnxruntime.so"
                        });
                    }
                    ocr_meta = ocr_meta.push(
                        text(format!("缺失文件：{}", missing.join("、")))
                            .size(13)
                            .color(theme::WARN),
                    );
                }
                let dylib = self
                    .local_ocr
                    .dylib_path
                    .as_ref()
                    .map_or_else(|| "未找到".into(), |p| p.display().to_string());
                ocr_meta = ocr_meta
                    .push(
                        text(format!("ONNX Runtime：{dylib}"))
                            .size(13)
                            .font(Font::MONOSPACE)
                            .color(theme::TEXT_SECONDARY),
                    )
                    .push(
                        text(format!("OCR 目录：{}", self.local_ocr.models_dir.display()))
                            .size(13)
                            .font(Font::MONOSPACE)
                            .color(theme::TEXT_SECONDARY),
                    );

                let ocr_card = card_wrap(
                    column![
                        row![
                            section_title("本地文字识别 (PP-OCR)").width(Fill),
                            ocr_badge,
                        ]
                        .align_y(Center),
                        container(ocr_meta)
                            .width(Fill)
                            .padding(12)
                            .style(theme::card_muted),
                        row![
                            button(
                                text(if self.downloading_ocr {
                                    "下载中…"
                                } else {
                                    "下载离线 OCR 模型"
                                })
                                .size(13),
                            )
                            .padding(Padding::from([7, 14]))
                            .style(theme::btn_primary)
                            .on_press_maybe((!self.downloading_ocr).then_some(DownloadOcr)),
                            button(text("添加本地 OCR 源").size(13))
                                .padding(Padding::from([7, 14]))
                                .style(theme::btn_secondary)
                                .on_press(AddLocalOcr),
                            button(text("清理 OCR 模型").size(13))
                                .padding(Padding::from([7, 14]))
                                .style(theme::btn_danger)
                                .on_press_maybe((!self.downloading_ocr).then_some(ClearOcr)),
                        ]
                        .spacing(8)
                        .wrap(),
                    ]
                    .spacing(12)
                    .into(),
                );

                let llm_ready =
                    self.local_llm.ollama.is_some() || self.local_llm.llama_server.is_some();
                let llm_badge = if llm_ready {
                    badge("引擎可用".into(), theme::badge_success)
                } else {
                    badge("未检测到引擎".into(), theme::badge_warn)
                };

                let llama_bin = self
                    .local_llm
                    .llama_server
                    .as_ref()
                    .map_or_else(|| "未检测到".into(), |p| p.display().to_string());
                let ollama_bin = self
                    .local_llm
                    .ollama
                    .as_ref()
                    .map_or_else(|| "未检测到".into(), |p| p.display().to_string());
                let vulkan_icd = self
                    .local_llm
                    .vulkan_icd
                    .as_ref()
                    .map_or_else(|| "未检测到".into(), |p| p.display().to_string());

                let gguf_line = if self.local_llm.gguf_models.is_empty() {
                    "已扫描 GGUF：无（可将 .gguf 放入 LLM 目录）".to_string()
                } else {
                    let names: Vec<String> = self
                        .local_llm
                        .gguf_models
                        .iter()
                        .map(|p| {
                            p.file_name().map_or_else(
                                || p.display().to_string(),
                                |n| n.to_string_lossy().into_owned(),
                            )
                        })
                        .collect();
                    format!("已扫描 GGUF（{} 个）：{}", names.len(), names.join("、"))
                };

                let llm_meta = column![
                    text(format!("llama-server：{llama_bin}"))
                        .size(13)
                        .font(Font::MONOSPACE)
                        .color(theme::TEXT_SECONDARY),
                    text(format!("ollama：{ollama_bin}"))
                        .size(13)
                        .font(Font::MONOSPACE)
                        .color(theme::TEXT_SECONDARY),
                    text(format!("独显 Vulkan ICD：{vulkan_icd}"))
                        .size(13)
                        .font(Font::MONOSPACE)
                        .color(theme::TEXT_SECONDARY),
                    text(format!("LLM 目录：{}", self.local_llm.models_dir.display()))
                        .size(13)
                        .font(Font::MONOSPACE)
                        .color(theme::TEXT_SECONDARY),
                    text(gguf_line).size(13).color(theme::TEXT_SECONDARY),
                ]
                .spacing(6);

                let llm_card = card_wrap(
                    column![
                        row![
                            section_title("本地大模型 (Ollama / llama.cpp)").width(Fill),
                            llm_badge,
                        ]
                        .align_y(Center),
                        container(llm_meta)
                            .width(Fill)
                            .padding(12)
                            .style(theme::card_muted),
                        row![
                            button(text("添加本地 Ollama 源").size(13))
                                .padding(Padding::from([7, 14]))
                                .style(theme::btn_primary)
                                .on_press(AddLocalOllama),
                            button(text("添加托管 llama-server 源").size(13))
                                .padding(Padding::from([7, 14]))
                                .style(theme::btn_secondary)
                                .on_press(AddManagedLlama),
                            button(text("刷新状态").size(13))
                                .padding(Padding::from([7, 14]))
                                .style(theme::btn_secondary)
                                .on_press(RefreshOffline),
                            button(text("打开模型目录").size(13))
                                .padding(Padding::from([7, 14]))
                                .style(theme::btn_ghost)
                                .on_press(Open(dir)),
                        ]
                        .spacing(8)
                        .wrap(),
                    ]
                    .spacing(12)
                    .into(),
                );

                let ecdict_path = scano_translate::default_ecdict_path();
                let ecdict_ready = ecdict_path.as_ref().is_some_and(|p| p.is_file());
                let ecdict_badge = if ecdict_ready {
                    badge("已就绪".into(), theme::badge_accent)
                } else {
                    badge("未放置词库".into(), theme::badge_neutral)
                };
                let ecdict_path_str = ecdict_path
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| "未知目录".into());
                let ecdict_dir = ecdict_path
                    .as_ref()
                    .and_then(|p| p.parent())
                    .map(PathBuf::from)
                    .unwrap_or_else(home);
                let ecdict_card = card_wrap(
                    column![
                        row![
                            section_title("离线英汉词典 (ECDICT)").width(Fill),
                            ecdict_badge,
                        ]
                        .align_y(Center),
                        container(
                            column![
                                text("将开源 ECDICT SQLite 词库文件 stardict.db 放入下方路径后即可 0ms 离线查词（含音标、四六级/雅思标签、词形变化）。")
                                    .size(12.5)
                                    .color(theme::TEXT_SECONDARY),
                                text(format!("词库路径：{ecdict_path_str}"))
                                    .size(12.5)
                                    .font(Font::MONOSPACE)
                                    .color(theme::TEXT_MUTED),
                            ]
                            .spacing(6),
                        )
                        .width(Fill)
                        .padding(12)
                        .style(theme::card_muted),
                        row![
                            button(text("打开词库目录").size(13))
                                .padding(Padding::from([7, 14]))
                                .style(theme::btn_secondary)
                                .on_press(Open(ecdict_dir)),
                            button(text("刷新状态").size(13))
                                .padding(Padding::from([7, 14]))
                                .style(theme::btn_ghost)
                                .on_press(RefreshOffline),
                        ]
                        .spacing(8),
                    ]
                    .spacing(12)
                    .into(),
                );

                body = body
                    .push(ocr_card)
                    .push(h_divider())
                    .push(llm_card)
                    .push(h_divider())
                    .push(ecdict_card);
            }
            5 => {
                let results = self.history.search(&self.query);
                let top_row = row![
                    text_input("搜索原文或译文…", &self.query)
                        .style(theme::input)
                        .size(14)
                        .padding(Padding::from([9, 12]))
                        .on_input(Search)
                        .width(Fill),
                    text(format!("{} 条", results.len()))
                        .size(12.5)
                        .color(theme::TERTIARY),
                    button(text("清空全部").size(13).color(theme::SECONDARY))
                        .padding(Padding::from([7, 12]))
                        .style(theme::btn_ghost)
                        .on_press(Clear),
                ]
                .spacing(10)
                .align_y(Center);
                body = body.push(top_row);

                if results.is_empty() {
                    body = body.push(
                        container(
                            text("暂无匹配的翻译历史记录。")
                                .size(15)
                                .color(theme::SECONDARY),
                        )
                        .padding(Padding::from([32, 0])),
                    );
                } else {
                    let slivers = [Tide::Listening, Tide::Speaking, Tide::Idle];
                    let mut list = column![].width(Fill);
                    for (i, h) in results.iter().enumerate() {
                        let flat_src: String = h
                            .source_text
                            .split_whitespace()
                            .collect::<Vec<_>>()
                            .join(" ");
                        let src = if flat_src.chars().count() > 78 {
                            format!("{}…", flat_src.chars().take(78).collect::<String>())
                        } else {
                            flat_src
                        };
                        let sliver = container(text(""))
                            .width(3)
                            .height(34)
                            .style(theme::tide_sliver(slivers[i % 3]));
                        let mut col = column![
                            text(src)
                                .size(theme::HISTORY_ITEM_SIZE)
                                .color(theme::INK),
                        ]
                        .spacing(4)
                        .width(Fill);
                        if let Some(r) = h.results.first() {
                            let flat_dst: String = r
                                .translated_text
                                .split_whitespace()
                                .collect::<Vec<_>>()
                                .join(" ");
                            let dst = if flat_dst.chars().count() > 96 {
                                format!("{}…", flat_dst.chars().take(96).collect::<String>())
                            } else {
                                flat_dst
                            };
                            col = col.push(
                                text(format!("{} · {}", r.provider_name, dst))
                                    .size(13)
                                    .color(theme::SECONDARY),
                            );
                        }
                        list = list
                            .push(
                                container(
                                    row![sliver, col]
                                        .spacing(14)
                                        .align_y(Center)
                                        .width(Fill),
                                )
                                .width(Fill)
                                .padding(Padding::from([14, 2])),
                            )
                            .push(h_divider());
                    }
                    body = body.push(list);
                }
                body = body.push(container(text("")).height(60));
            }
            _ => {
                let data_dir = data();
                let about_card = container(
                    column![
                        row![
                            text("Scano")
                                .size(theme::BRAND_LARGE_SIZE)
                                .font(theme::ui_semibold())
                                .color(theme::INK),
                            badge(
                                format!("v{}", env!("CARGO_PKG_VERSION")),
                                theme::badge_accent,
                            ),
                        ]
                        .spacing(10)
                        .align_y(Center),
                        text("纯 Rust + iced 0.14 · 跨平台原位截图翻译与浮窗划词工具")
                            .size(14)
                            .color(theme::TEXT_SECONDARY),
                        h_divider(),
                        container(
                            column![
                                text(format!("配置文件：{}", path.display()))
                                    .size(13)
                                    .font(Font::MONOSPACE)
                                    .color(theme::TEXT_SECONDARY),
                                text(format!("数据目录：{}", data_dir.display()))
                                    .size(13)
                                    .font(Font::MONOSPACE)
                                    .color(theme::TEXT_SECONDARY),
                            ]
                            .spacing(6),
                        )
                        .width(Fill)
                        .padding(12)
                        .style(theme::card_muted),
                        row![
                            button(text("打开数据目录").size(13))
                                .padding(Padding::from([7, 14]))
                                .style(theme::btn_secondary)
                                .on_press(Open(data_dir)),
                        ],
                    ]
                    .spacing(14),
                )
                .max_width(540)
                .width(Fill)
                .padding(24)
                .style(theme::card);

                body = body.push(container(about_card).width(Fill).center_x(Fill));
            }
        }

        let titlebar = row![
            mouse_area(container(text("")).width(Fill).height(Fill))
                .on_press(DragWindow)
                .on_double_click(MaximizeWindow)
                .on_right_press(ShowWindowMenu),
            window_controls(MinimizeWindow, MaximizeWindow, CloseWindow, false),
        ]
        .height(46)
        .padding(Padding {
            top: 8.0,
            right: 12.0,
            bottom: 0.0,
            left: 0.0,
        })
        .align_y(Center);

        let header = column![
            text(PAGES[self.page])
                .size(theme::PAGE_TITLE_SIZE)
                .font(theme::ui_semibold())
                .color(theme::INK),
            text(PAGE_SUBTITLES[self.page])
                .size(13)
                .color(theme::SECONDARY),
        ]
        .spacing(4);

        let mut main_col = column![
            header,
            scrollable(body)
                .width(Fill)
                .height(Fill)
                .direction(theme::slim_scrollbar_dir())
                .style(theme::scrollable),
        ]
        .spacing(18)
        .width(Fill)
        .height(Fill);

        if !self.status.is_empty() {
            main_col = main_col.push(
                container(text(&self.status).size(13).color(theme::TEXT_SECONDARY))
                    .width(Fill)
                    .padding(Padding::from([8, 12]))
                    .style(theme::status_banner),
            );
        }

        let main_body = container(main_col)
            .width(Fill)
            .height(Fill)
            .padding(Padding {
                top: 4.0,
                right: 28.0,
                bottom: 20.0,
                left: 28.0,
            });
        let main_pane = column![titlebar, main_body].width(Fill).height(Fill);

        theme::wrap_window_frame(row![sidebar, v_divider, main_pane].width(Fill).height(Fill))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{App, Msg, WindowKind};
    use std::collections::HashMap;
    #[derive(Default)]
    struct Keys(HashMap<String, String>);
    impl SecretStore for Keys {
        fn get(&self, k: &str) -> io::Result<Option<String>> {
            Ok(self.0.get(k).cloned())
        }
        fn set(&mut self, k: &str, v: &str) -> io::Result<()> {
            self.0.insert(k.into(), v.into());
            Ok(())
        }
    }

    #[test]
    fn formats_recorded_hotkeys() {
        use iced::keyboard::{Modifiers, key::Code};
        assert_eq!(format_recorded_hotkey(Code::KeyQ, Modifiers::ALT, 0).as_deref(), Some("Alt+Q"));
        assert_eq!(
            format_recorded_hotkey(Code::KeyA, Modifiers::CTRL | Modifiers::SHIFT, 0).as_deref(),
            Some("Ctrl+Shift+A")
        );
        assert_eq!(format_recorded_hotkey(Code::F4, Modifiers::empty(), 0).as_deref(), Some("F4"));
        assert_eq!(format_recorded_hotkey(Code::KeyQ, Modifiers::empty(), 0), None);
        for code in [Code::KeyT, Code::KeyP, Code::Enter] {
            for idx in 0..3 {
                assert_eq!(format_recorded_hotkey(code, Modifiers::empty(), idx), None);
            }
            assert!(format_recorded_hotkey(code, Modifiers::empty(), 3).is_some());
        }
        assert_eq!(format_recorded_hotkey(Code::Enter, Modifiers::CTRL, 3).as_deref(), Some("Ctrl+Enter"));
        assert!(is_modifier_code(Code::AltLeft));
    }

    #[test]
    fn pin_overlay_records_clears_and_resets() {
        use iced::keyboard::{Modifiers, key::{Code, Physical}};
        let mut cfg = Arc::new(AppConfig::default());
        let mut s = SettingsState::new(&cfg);
        let path = std::env::temp_dir().join(format!("scano-pin-{}.toml", std::process::id()));
        let _ = s.update(Page(1), &mut cfg, Ok(path.clone()));
        let _ = s.view(&cfg);
        let _ = s.update(StartRecordHotkey(3), &mut cfg, Ok(path.clone()));
        s.record_hotkey(Physical::Code(Code::KeyP), Modifiers::empty(), &mut cfg, Ok(path.clone()));
        assert_eq!(AppConfig::load(&path).unwrap().hotkeys.pin_overlay, "P");
        assert!(!s.is_recording_hotkey());
        let _ = s.update(ClearHotkey(3), &mut cfg, Ok(path.clone()));
        assert!(cfg.hotkeys.pin_overlay.is_empty());
        let _ = s.update(ResetHotkeys, &mut cfg, Ok(path.clone()));
        assert_eq!(cfg.hotkeys.pin_overlay, "Ctrl+W");
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn translation_categories_and_local_prompt() {
        let mut cfg = Arc::new(AppConfig::default());
        let mut s = SettingsState::new(&cfg);
        let mut keys = Keys::default();
        let path = std::env::temp_dir().join(format!("scano-llm-{}.toml", std::process::id()));
        let _ = s.apply(Page(2), &mut cfg, Ok(path.clone()), &mut keys).unwrap();
        assert_eq!(s.form.kind, "DeepL");
        assert!(!s.form.is_llm);
        let _ = s.apply(TranslateCategory(true), &mut cfg, Ok(path.clone()), &mut keys).unwrap();
        assert_eq!(s.form.kind, "OpenAiCompat");
        assert_eq!(s.form.prompt, scano_translate::DEFAULT_LLM_PROMPT);
        s.form.key = "unused".into();
        let _ = s.apply(Provider("LocalLlama".into()), &mut cfg, Ok(path.clone()), &mut keys).unwrap();
        assert!(s.form.key.is_empty());
        assert!(!s.form.name.is_empty());
        s.form.prompt = "custom".into();
        let _ = s.apply(Save, &mut cfg, Ok(path.clone()), &mut keys).unwrap();
        let i = cfg.translate_profiles.len() - 1;
        let _ = s.apply(Action(i, Op::Edit), &mut cfg, Ok(path.clone()), &mut keys).unwrap();
        assert!(s.form.is_llm);
        assert_eq!(s.form.prompt, "custom");
        let _ = s.apply(TranslateCategory(false), &mut cfg, Ok(path.clone()), &mut keys).unwrap();
        assert!(s.form.url.is_empty() && s.form.model.is_empty() && s.form.prompt.is_empty());
        assert!(keys.0.is_empty());
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn independent_profiles_and_live_config() {
        let mut app =
            App {
                windows: HashMap::new(),
                geometry: Default::default(),
                popup_focused: false,
                settings_size: None,
                ocr_size: None,
                clipboard: None,
                cfg: Arc::default(),
                capturing: false,
                #[cfg(windows)]
                _tray: None,
                #[cfg(windows)]
                hotkeys: None,
                #[cfg(windows)]
                win_overlay: None,
            };
        let _ =
            app.update(Msg::Command(scano_core::ipc::IpcCommand::OpenSettings));
        let _ =
            app.update(Msg::Command(scano_core::ipc::IpcCommand::OpenSettings));
        assert_eq!(app.windows.len(),1);
        let WindowKind::Settings(s) =
            app.windows.values_mut().next().unwrap() else { panic!() };
        let path =
            std::env::temp_dir().join(format!("scano-settings-{}.toml",std::process::id()));
        let mut keys = Keys::default();
        let mut send =
            |e|
                {
                    let _ =
                        s.apply(e, &mut app.cfg, Ok(path.clone()),
                                &mut keys).unwrap();
                    if path.exists() {
                        assert_eq!(AppConfig::load(&path).unwrap(),*app.cfg)
                    }
                };
        send(Page(2));
        for name in ["one", "two"] {
            send(TranslateCategory(true));
            for (field, value) in
                [(Field::Name, name), (Field::Url, "https://example.com"),
                        (Field::Model, "model"), (Field::Prompt, "custom"),
                        (Field::Key, &format!("private-{name}"))] {
                send(Input(field, value.into()))
            }
            send(Save)
        }
        send(Action(6, Op::Up));
        send(Action(5, Op::Default));
        send(Action(5, Op::Popup));
        send(Action(5, Op::Edit));
        send(Input(Field::Name, "renamed".into()));
        send(Save);
        send(Action(5, Op::Down));
        send(Action(5, Op::Delete));
        assert_eq!(app.cfg.screenshot_default_id,"renamed");
        assert_eq!(app.cfg.popup_enabled_ids.last().unwrap(),"renamed");
        assert_eq!(app.cfg.translate_profiles.len(),6);
        assert_eq!(split_prompt(&app.cfg.translate_profiles[5]).1,"custom");
        assert_eq!(keys.0["translate/renamed"],"private-two");
        assert_eq!(keys.0["translate/one"],"private-one");
        assert!(!fs::read_to_string(&path).unwrap().contains("private-"));
        fs::remove_file(path).unwrap()
    }
    #[test]
    fn ocr_order_and_default_repair() {
        let mut cfg = AppConfig::default();
        let mut keys = Keys::default();
        let form =
            Form {
                name: "cloud".into(),
                kind: "Tencent".into(),
                key: "id:secret".into(),
                ..Default::default()
            };
        let list = &mut cfg.ocr_profiles;
        let default = &mut cfg.default_ocr_id;
        upsert(list, default, &OCR, &form, "ocr", &mut keys).unwrap();
        assert_eq!(keys.0["ocr/cloud"],"id:secret");
        modify(list, default, 1, Op::Up).unwrap();
        modify(list, default, 0, Op::Default).unwrap();
        assert_eq!(default,"cloud");
        modify(list, default, 0, Op::Delete).unwrap();
        assert_eq!(default,"youdao");
    }
    #[test]
    fn changing_service_cannot_reuse_key() {
        let mut cfg = AppConfig::default();
        let mut keys = Keys::default();
        let mut form = Form {
            name: "service".into(), kind: "DeepL".into(), key: "private".into(),
            ..Default::default()
        };
        let list = &mut cfg.translate_profiles;
        let default = &mut cfg.screenshot_default_id;
        upsert(list, default, &TRANS, &form, "translate", &mut keys).unwrap();
        form.editing = Some(form.name.clone());
        form.kind = "OpenAiCompat".into();
        form.url = "https://example.com".into();
        form.model = "test".into();
        form.key.clear();
        assert!(upsert(list, default, &TRANS, &form, "translate", &mut keys).is_err());
        assert_eq!(list.last().unwrap().provider, T::DeepL);
    }

    #[test]
    fn failed_save_preserves_snapshot() {
        let mut cfg = Arc::new(AppConfig::default());
        let before = cfg.clone();
        let mut s = SettingsState::new(&cfg);
        s.limit = "42".into();
        let _ =
            s.update(SaveLimit, &mut cfg,
                Err(io::Error::other("unwritable")));
        assert!(Arc::ptr_eq(&before,&cfg));
        assert!(s.status.contains("unwritable"));
    }

    #[test]
    fn offline_model_quick_add_profiles() {
        let mut cfg = Arc::new(AppConfig::default());
        let mut s = SettingsState::new(&cfg);
        let mut keys = Keys::default();
        let path = std::env::temp_dir().join(format!("scano-offline-{}.toml", std::process::id()));
        s.local_llm.gguf_models = vec![PathBuf::from("/tmp/qwen2.5-3b-q4.gguf")];

        let _ = s.apply(AddLocalOcr, &mut cfg, Ok(path.clone()), &mut keys).unwrap();
        assert!(cfg.ocr_profiles.iter().any(|p| p.id == "local-oar" && p.provider == O::LocalOar));
        let count_ocr = cfg.ocr_profiles.len();
        let _ = s.apply(AddLocalOcr, &mut cfg, Ok(path.clone()), &mut keys).unwrap();
        assert_eq!(cfg.ocr_profiles.len(), count_ocr);

        let _ = s.apply(AddLocalOllama, &mut cfg, Ok(path.clone()), &mut keys).unwrap();
        let ollama = cfg.translate_profiles.iter().find(|p| p.id == "ollama").unwrap();
        assert_eq!(ollama.provider, T::LocalLlama);
        assert_eq!(ollama.endpoint.as_deref(), Some("http://127.0.0.1:11434"));
        assert_eq!(ollama.model.as_deref(), Some("qwen2.5:3b"));

        let _ = s.apply(AddManagedLlama, &mut cfg, Ok(path.clone()), &mut keys).unwrap();
        let managed = cfg.translate_profiles.iter().find(|p| p.id == "llama-managed").unwrap();
        assert_eq!(managed.provider, T::LocalLlama);
        assert_eq!(managed.endpoint.as_deref(), Some("managed"));
        assert_eq!(managed.model.as_deref(), Some("qwen2.5-3b-q4.gguf"));

        let _ = fs::remove_file(path);
    }

    #[test]
    fn quick_add_free_providers_and_chinese_labels() {
        assert_eq!(ocr_provider_label("YoudaoFree"), "有道免费 OCR");
        assert_eq!(translate_provider_label("YoudaoFree"), "有道截图一体化 (免 Key)");
        assert_eq!(translate_provider_label("YoudaoWebFree"), "有道网页翻译 (免 Key)");
        let mut cfg = Arc::new(AppConfig::default());
        let mut s = SettingsState::new(&cfg);
        let mut keys = Keys::default();
        let path = std::env::temp_dir().join(format!(
            "scano-quick-free-{}.toml",
            std::process::id()
        ));

        let _ = s.apply(Page(2), &mut cfg, Ok(path.clone()), &mut keys).unwrap();
        for (id, kind) in BUILTIN_FREE_TRANSLATORS {
            if !cfg.translate_profiles.iter().any(|p| p.provider == kind) {
                let _ = s
                    .apply(AddQuickFree(id, kind), &mut cfg, Ok(path.clone()), &mut keys)
                    .unwrap();
            }
            let i = cfg.translate_profiles.iter().position(|p| p.provider == kind).unwrap();
            let _ = s.apply(Action(i, Op::Edit), &mut cfg, Ok(path.clone()), &mut keys).unwrap();
            assert!(!s.form.is_llm);
            let _ = s.view(&cfg);
            let _ = s.apply(Save, &mut cfg, Ok(path.clone()), &mut keys).unwrap();
            let _ = s.apply(Action(i, Op::Delete), &mut cfg, Ok(path.clone()), &mut keys).unwrap();
            assert!(!cfg.translate_profiles.iter().any(|p| p.provider == kind));
            let _ = s.view(&cfg);
            let _ = s
                .apply(AddQuickFree(id, kind), &mut cfg, Ok(path.clone()), &mut keys)
                .unwrap();
            assert!(cfg
                .translate_profiles
                .iter()
                .any(|p| p.id == id && p.provider == kind));
        }
        let count = cfg.translate_profiles.len();
        let _ = s
            .apply(
                AddQuickFree("bing", T::BingFree),
                &mut cfg,
                Ok(path.clone()),
                &mut keys,
            )
            .unwrap();
        assert_eq!(cfg.translate_profiles.len(), count);
        assert!(s.status.contains("已添加"));

        // BilibiliFree allows optional model and requires no API key.
        let mut list = cfg.translate_profiles.clone();
        let mut default = cfg.screenshot_default_id.clone();
        let form = Form {
            name: "bili-9b".into(),
            kind: "BilibiliFree".into(),
            model: "index-mt-9b".into(),
            ..Default::default()
        };
        upsert(&mut list, &mut default, &TRANS, &form, "translate", &mut keys).unwrap();
        let bili = list.iter().find(|p| p.id == "bili-9b").unwrap();
        assert_eq!(bili.provider, T::BilibiliFree);
        assert_eq!(bili.model.as_deref(), Some("index-mt-9b"));
        assert!(keys.0.is_empty());

        for kind in [
            T::BilibiliFree,
            T::MicrosoftFree,
            T::IcibaFree,
            T::YandexFree,
        ] {
            let profile = TranslateProfile::new("test-free", kind);
            assert_eq!(crate::pipeline::secret(&profile).unwrap(), None);
        }

        let _ = fs::remove_file(path);
    }
}
