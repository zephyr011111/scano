use crate::{
    icons::{Icon, icon, window_controls},
    theme,
};
use iced::{
    Center, Element, Fill, Font, Length, Padding, Task, mouse,
    widget::{
        Space, button, column, container, mouse_area, pick_list, row, scrollable,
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
const TRANS: [T; 14] = [
    T::VolcengineFree,
    T::BingFree,
    T::GoogleFree,
    T::YoudaoWebFree,
    T::BilibiliFree,
    T::MicrosoftFree,
    T::YoudaoFree,
    T::YandexFree,
    T::OpenAiCompat,
    T::DeepL,
    T::YoudaoCloud,
    T::Baidu,
    T::Tencent,
    T::Aliyun,
];
const BUILTIN_FREE_TRANSLATORS: [(&str, T); 8] = [
    ("youdao", T::YoudaoFree),
    ("volcengine", T::VolcengineFree),
    ("bing", T::BingFree),
    ("google", T::GoogleFree),
    ("youdao_web", T::YoudaoWebFree),
    ("bilibili", T::BilibiliFree),
    ("microsoft", T::MicrosoftFree),
    ("yandex", T::YandexFree),
];
const TRADITIONAL: [T; 5] = [T::DeepL, T::YoudaoCloud, T::Baidu, T::Tencent, T::Aliyun];
const LLM: [T; 1] = [T::OpenAiCompat];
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
    UiScale(u8),
    PinShadowPreset(&'static str),
    PinShadowInput(String),
    SavePinShadow,
    PinCornerInput(String),
    SavePinCorner,
    PinCornerStep(i8),
    PinSaveDirInput(String),
    SavePinSaveDir,
    SetProxyMode(ProxyMode),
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
    DeleteHistory(u64),
    HoverHistory(Option<u64>),
    Action(usize, Op),
    EnableDisabled(usize),
    DeleteDisabled(usize),
    StartDragRow(usize),
    ToggleShowKey,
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
    AddBuiltinYoudaoOcr,
    AddQuickFree(&'static str, T),
}
#[derive(Clone,Copy,Debug)]
pub enum Op {
    #[cfg_attr(not(test), allow(dead_code))]
    Up,
    #[cfg_attr(not(test), allow(dead_code))]
    Down,
    Default,
    Popup,
    Delete,
    Edit,
    Probe,
}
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
    show_key: bool,
}
#[derive(Clone, Copy, Debug)]
struct DragReorder {
    ocr: bool,
    index: usize,
    anchor_y: Option<f32>,
    moved: bool,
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
    hovered_history: Option<u64>,
    query: String,
    pub cleared: bool,
    pub deleted_history_id: Option<u64>,
    pub hotkeys_changed: bool,
    recording_hotkey: Option<usize>,
    dragging: Option<DragReorder>,
    local_ocr: scano_ocr::LocalOcrStatus,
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
        "YoudaoFree" => "有道在线识别",
        "YoudaoCloud" => "有道智云识别",
        "Baidu" => "百度云识别",
        "Tencent" => "腾讯云识别",
        "LocalOar" => "本地极速识别",
        other => other,
    }
}

fn friendly_accelerator_label(raw: &str) -> &str {
    match raw {
        "WebGPU (Vulkan 独显)" => "独显加速 (Vulkan)",
        "DirectML GPU / CPU" => "显卡加速 (DirectML)",
        "CUDA GPU" => "独显加速 (CUDA)",
        "CPU" => "处理器运行 (CPU)",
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
        "BilibiliFree" => "哔哩哔哩翻译 (免 Key)",
        "MicrosoftFree" => "微软翻译 (免 Key)",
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

#[derive(Clone, Debug, PartialEq, Eq)]
struct ProfilePick {
    idx: usize,
    label: String,
}

impl std::fmt::Display for ProfilePick {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.label)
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
            | "bilibili" | "microsoft" | "iciba" | "yandex" | "local-ocr" | "local-oar"
    );
    if is_builtin_id || id == label || id == clean_label {
        let sub = if ocr {
            match kind {
                "LocalOar" => Some("本地离线 · 仅支持中/英/日".to_string()),
                _ => None,
            }
        } else if kind == "YoudaoFree" {
            Some("仅截图".to_string())
        } else {
            None
        };
        (clean_label.to_string(), sub)
    } else {
        (id.to_string(), Some(clean_label.to_string()))
    }
}

fn is_llm(kind: &str) -> bool {
    kind == "OpenAiCompat"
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
    if parts.is_empty() && !allow_bare && idx < 3 {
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
    PartialEq>(list: &mut Vec<Profile<K>>, disabled_list: &[Profile<K>], default: &mut String, kinds: &[K],
    f: &Form, scope: &str, store: &mut dyn SecretStore) -> Result<()> {
    let name = f.name.trim();
    if name.is_empty() { return Err("请输入名称".into()) }
    let old = f.editing.as_deref();
    if old != Some(name) && list.iter().chain(disabled_list.iter()).any(|p| p.id == name) {
        return Err("名称已存在（含已停用列表）".into())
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

fn badge<'a>(label: String, style: fn(&iced::Theme) -> container::Style) -> Element<'a, Event> {
    container(text(label).size(12))
        .padding(Padding::from([2, 8]))
        .style(style)
        .into()
}

fn group_section<'a>(title: &'a str, content: impl Into<Element<'a, Event>>) -> Element<'a, Event> {
    column![theme::small_title(title), theme::group_card(content)]
        .spacing(8)
        .width(Fill)
        .into()
}

fn padded_card<'a>(content: impl Into<Element<'a, Event>>) -> Element<'a, Event> {
    container(content)
        .width(Fill)
        .padding(16)
        .style(theme::card)
        .into()
}

fn is_builtin_translate_free(p: &TranslateProfile) -> bool {
    BUILTIN_FREE_TRANSLATORS
        .iter()
        .any(|&(id, kind)| p.id == id && p.provider == kind)
}

fn is_builtin_ocr_free(p: &OcrProfile) -> bool {
    (p.id == "youdao" && p.provider == O::YoudaoFree)
        || (matches!(p.id.as_str(), "local-ocr" | "local-oar") && p.provider == O::LocalOar)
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
            hovered_history: None,
            query: String::new(),
            cleared: false,
            deleted_history_id: None,
            hotkeys_changed: false,
            recording_hotkey: None,
            dragging: None,
            local_ocr: scano_ocr::inspect_local_ocr(&scano_ocr::default_ocr_models_dir()),
            downloading_ocr: false,
        }
    }
    pub fn is_dragging(&self) -> bool {
        self.dragging.is_some()
    }
    pub fn drag_move(&mut self, cursor_y: f32, cfg: &mut Arc<AppConfig>) {
        let Some(drag) = self.dragging.as_mut() else {
            return;
        };
        let anchor = match drag.anchor_y {
            Some(y) => y,
            None => {
                drag.anchor_y = Some(cursor_y);
                return;
            }
        };
        let step = 48.0_f32;
        let threshold = 28.0_f32;
        let delta = cursor_y - anchor;
        let len = if drag.ocr {
            cfg.ocr_profiles.len()
        } else {
            cfg.translate_profiles.len()
        };
        if len < 2 {
            return;
        }
        let mut c = (**cfg).clone();
        let mut changed = false;
        let mut cur_idx = drag.index;
        let mut cur_anchor = anchor;
        if delta >= threshold && cur_idx + 1 < len {
            if drag.ocr {
                c.ocr_profiles.swap(cur_idx, cur_idx + 1);
            } else {
                c.translate_profiles.swap(cur_idx, cur_idx + 1);
            }
            cur_idx += 1;
            cur_anchor += step;
            changed = true;
        } else if delta <= -threshold && cur_idx > 0 {
            if drag.ocr {
                c.ocr_profiles.swap(cur_idx, cur_idx - 1);
            } else {
                c.translate_profiles.swap(cur_idx, cur_idx - 1);
            }
            cur_idx -= 1;
            cur_anchor -= step;
            changed = true;
        }
        if changed {
            drag.index = cur_idx;
            drag.anchor_y = Some(cur_anchor);
            drag.moved = true;
            *cfg = Arc::new(c);
        }
    }
    pub fn drag_end(&mut self, cfg: &Arc<AppConfig>, path: io::Result<PathBuf>) {
        let Some(drag) = self.dragging.take() else {
            return;
        };
        if drag.moved {
            match path.and_then(|p| cfg.save(p)) {
                Ok(()) => self.status = "排序已更新".into(),
                Err(e) => self.status = format!("保存排序失败：{e}"),
            }
        }
    }
    fn refresh_offline(&mut self) {
        self.local_ocr = scano_ocr::inspect_local_ocr(&scano_ocr::default_ocr_models_dir());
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
        let keep_status = matches!(event, OcrDownloaded(_));
        let reset_after = matches!(event, Save | Import | Action(_, Op::Delete) | DeleteDisabled(_));
        c.general.autostart = self.auto;
        match event {
            Page(i) => {
                self.page = i;
                self.recording_hotkey = None;
                self.dragging = None;
                self.hovered_history = None;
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
            UiScale(pct) => {
                c.general.ui_scale = pct.clamp(75, 150);
                save = true;
                self.status = format!("界面缩放已设为 {}%", c.general.ui_scale);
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
            SetProxyMode(mode) => {
                c.general.proxy_mode = mode;
                c.general.use_system_proxy = mode == ProxyMode::System;
                save = true;
                self.status = match mode {
                    ProxyMode::System => "已切换为系统代理".into(),
                    ProxyMode::Direct => "已切换为直连".into(),
                    ProxyMode::Custom => "已切换为自定义代理".into(),
                };
            }
            CustomProxyInput(s) => self.custom_proxy_input = s,
            SaveCustomProxy => {
                let trimmed = self.custom_proxy_input.trim().to_string();
                if !scano_translate::validate_proxy_url(&trimmed) {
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
                opts.create(true).truncate(true).write(true).open(&temp)?.write_all(content.as_bytes())?;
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
                    4 => c.hotkeys.to_popup_overlay.clear(),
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
                    let def = HotkeyConfig::default();
                    c.hotkeys.pin_overlay = def.pin_overlay;
                    c.hotkeys.to_popup_overlay = def.to_popup_overlay;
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
                    let updating = self.local_ocr.needs_update;
                    self.downloading_ocr = true;
                    crate::pipeline::unload_local_ocr();
                    self.status = if updating {
                        "正在更新本地识别模型与加速组件（国内高速源，无需代理）…".into()
                    } else {
                        "正在下载本地识别模型与加速组件（国内高速源，无需代理）…".into()
                    };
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
                        crate::pipeline::unload_local_ocr();
                        self.local_ocr = status;
                        if !c.ocr_profiles.iter().any(|p| p.id == "local-oar" || p.provider == O::LocalOar) {
                            c.ocr_profiles.push(Profile::new("local-oar", O::LocalOar));
                            save = true;
                        }
                        self.status = if cfg!(windows) && scano_ocr::ort_runtime_loaded() {
                            "本地识别模型与加速组件已更新，请重启 Scano 使新组件生效".into()
                        } else {
                            "本地识别模型已就绪，可设为默认以显著加快识别速度".into()
                        };
                    }
                    Err(e) => {
                        self.refresh_offline();
                        self.status = format!("本地识别模型下载失败：{e}");
                    }
                }
            }
            ClearOcr => {
                if !self.downloading_ocr {
                    crate::pipeline::unload_local_ocr();
                    scano_ocr::clear_local_ocr_assets(&scano_ocr::default_ocr_models_dir())?;
                    self.refresh_offline();
                    self.status = "本地识别模型已清理".into();
                }
            }
            AddLocalOcr => {
                if let Some(existing) = c
                    .ocr_profiles
                    .iter()
                    .find(|p| p.id == "local-oar" || p.provider == O::LocalOar)
                {
                    let target_id = existing.id.clone();
                    if c.default_ocr_id == target_id {
                        self.status = "当前已默认使用本地极速识别".into();
                    } else {
                        c.default_ocr_id = target_id;
                        save = true;
                        self.status = "已切换为默认使用本地极速识别".into();
                    }
                } else {
                    c.ocr_profiles.push(Profile::new("local-oar", O::LocalOar));
                    c.default_ocr_id = "local-oar".into();
                    save = true;
                    self.status = "已启用并设为默认本地极速识别".into();
                }
            }
            AddBuiltinYoudaoOcr => {
                if !c.ocr_profiles.iter().any(|p| p.provider == O::YoudaoFree) {
                    c.ocr_profiles.push(Profile::new("youdao", O::YoudaoFree));
                    if c.default_ocr_id.is_empty() {
                        c.default_ocr_id = "youdao".into();
                    }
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
                self.hovered_history = None;
                self.cleared = true;
                self.status = "历史已清空".into()
            }
            DeleteHistory(id) => {
                if self.hovered_history == Some(id) {
                    self.hovered_history = None;
                }
                if self.history.remove(id) {
                    self.history.save(HistoryStore::default_history_path()?)?;
                    self.deleted_history_id = Some(id);
                }
            }
            HoverHistory(id) => {
                self.hovered_history = id;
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
            StartDragRow(i) => {
                let len = if ocr { c.ocr_profiles.len() } else { c.translate_profiles.len() };
                if len > 1 && i < len {
                    self.dragging = Some(DragReorder {
                        ocr,
                        index: i,
                        anchor_y: None,
                        moved: false,
                    });
                }
            }
            ToggleShowKey => {
                f.show_key = !f.show_key;
            }
            EnableDisabled(di) => {
                if ocr {
                    if di >= c.disabled_ocr_profiles.len() {
                        return Err("配置不存在".into());
                    }
                    let prof = c.disabled_ocr_profiles.remove(di);
                    if !c.ocr_profiles.iter().any(|p| p.id == prof.id) {
                        c.ocr_profiles.push(prof);
                    }
                    if c.default_ocr_id.is_empty() {
                        c.default_ocr_id = c.ocr_profiles.first().map(|p| p.id.clone()).unwrap_or_default();
                    }
                } else {
                    if di >= c.disabled_translate_profiles.len() {
                        return Err("配置不存在".into());
                    }
                    let prof = c.disabled_translate_profiles.remove(di);
                    if !c.translate_profiles.iter().any(|p| p.id == prof.id) {
                        c.translate_profiles.push(prof);
                    }
                    if c.screenshot_default_id.is_empty() {
                        c.screenshot_default_id = c.translate_profiles.first().map(|p| p.id.clone()).unwrap_or_default();
                    }
                    if c.popup_enabled_ids.is_empty() {
                        if let Some(first) = c.translate_profiles.iter().find(|p| p.provider != T::YoudaoFree) {
                            c.popup_enabled_ids.push(first.id.clone());
                        }
                    }
                }
                save = true;
            }
            DeleteDisabled(di) => {
                if ocr {
                    if di >= c.disabled_ocr_profiles.len() {
                        return Err("配置不存在".into());
                    }
                    let removed = c.disabled_ocr_profiles.remove(di);
                    let _ = store.delete(&format!("ocr/{}", removed.id));
                } else {
                    if di >= c.disabled_translate_profiles.len() {
                        return Err("配置不存在".into());
                    }
                    let removed = c.disabled_translate_profiles.remove(di);
                    let _ = store.delete(&format!("translate/{}", removed.id));
                }
                save = true;
            }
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
                let scope = if ocr { "ocr" } else { "translate" };
                let saved_key = if !kind.ends_with("Free") && !kind.starts_with("Local") {
                    store.get(&format!("{scope}/{name}"))?.unwrap_or_default()
                } else {
                    String::new()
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
                        key: saved_key,
                        show_key: false,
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
                    if matches!(op, Op::Delete) {
                        if c.ocr_profiles.len() <= 1 {
                            return Err("至少需要保留一个已启用的识别引擎".into());
                        }
                        let removed = c.ocr_profiles.get(i).ok_or("配置不存在")?.clone();
                        c.ocr_profiles.remove(i);
                        if removed.id == c.default_ocr_id {
                            c.default_ocr_id = c.ocr_profiles.first().map(|p| p.id.clone()).unwrap_or_default();
                        }
                        if !is_builtin_ocr_free(&removed)
                            && !c.disabled_ocr_profiles.iter().any(|p| p.id == removed.id)
                        {
                            c.disabled_ocr_profiles.push(removed);
                        }
                    } else {
                        modify(&mut c.ocr_profiles, &mut c.default_ocr_id, i, op)?
                    }
                } else {
                    let id = c.translate_profiles.get(i).ok_or("配置不存在")?.id.clone();
                    match op {
                        Op::Popup => {
                            c.popup_enabled_ids = vec![id];
                        }
                        Op::Delete => {
                            if c.translate_profiles.len() <= 1 {
                                return Err("至少需要保留一个已启用的翻译源".into());
                            }
                            let removed = c.translate_profiles.remove(i);
                            c.popup_enabled_ids.retain(|v| v != &id);
                            if id == c.screenshot_default_id {
                                c.screenshot_default_id = c
                                    .translate_profiles
                                    .first()
                                    .map(|p| p.id.clone())
                                    .unwrap_or_default();
                            }
                            if !is_builtin_translate_free(&removed)
                                && !c.disabled_translate_profiles.iter().any(|p| p.id == removed.id)
                            {
                                c.disabled_translate_profiles.push(removed);
                            }
                            if c.popup_enabled_ids.is_empty() {
                                if let Some(first) = c
                                    .translate_profiles
                                    .iter()
                                    .find(|p| p.provider != T::YoudaoFree)
                                {
                                    c.popup_enabled_ids.push(first.id.clone());
                                }
                            }
                        }
                        _ => {
                            modify(
                                &mut c.translate_profiles,
                                &mut c.screenshot_default_id,
                                i,
                                op,
                            )?;
                        }
                    }
                }
                save = true
            }
            Save => {
                if ocr {
                    upsert(
                        &mut c.ocr_profiles,
                        &c.disabled_ocr_profiles,
                        &mut c.default_ocr_id,
                        &OCR,
                        f,
                        "ocr",
                        store,
                    )?
                } else {
                    upsert(
                        &mut c.translate_profiles,
                        &c.disabled_translate_profiles,
                        &mut c.screenshot_default_id,
                        &TRANS,
                        f,
                        "translate",
                        store,
                    )?;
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
            if !keep_status {
                self.status = "配置已保存并生效".into();
            }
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
                self.status = if idx >= 3 {
                    "不支持该按键，请尝试 T、P、E、Enter 或组合键"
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
            4 => {
                c.hotkeys.to_popup_overlay = formatted.clone();
                "转到主窗口"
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
        let mut nav_items = column![].spacing(4).width(Fill);
        for (i, label) in PAGES.iter().enumerate() {
            nav_items = nav_items.push(
                button(text(*label).size(14))
                    .width(Fill)
                    .padding(Padding::from([9, 12]))
                    .style(theme::btn_nav(self.page == i))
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
                .padding(Padding {
                    top: 0.0,
                    right: 0.0,
                    bottom: 0.0,
                    left: 6.0,
                })
                .align_y(Center),
                nav_items,
            ]
            .spacing(16)
            .width(Fill),
        )
        .width(184)
        .height(Fill)
        .padding(Padding {
            top: 16.0,
            right: 8.0,
            bottom: 20.0,
            left: 14.0,
        })
        .style(theme::sidebar);

        let page_content = match self.page {
            0 => self.view_general_page(c),
            1 => self.view_hotkeys_page(c),
            2 => self.view_providers_page(c, false),
            3 => self.view_providers_page(c, true),
            4 => self.view_offline_page(c),
            5 => self.view_history_page(),
            _ => self.view_about_page(),
        };
        let body = container(page_content)
            .width(Fill)
            .padding(Padding {
                top: 0.0,
                right: 10.0,
                bottom: 20.0,
                left: 0.0,
            });

        let titlebar = row![
            theme::drag_strip(DragWindow, MaximizeWindow, ShowWindowMenu),
            window_controls(MinimizeWindow, MaximizeWindow, CloseWindow, false),
        ]
        .height(42)
        .padding(Padding {
            top: 6.0,
            right: 10.0,
            bottom: 0.0,
            left: 0.0,
        })
        .align_y(Center);

        let mut header_row = row![
            text(PAGES[self.page])
                .size(theme::PAGE_TITLE_SIZE)
                .font(theme::ui_semibold())
                .color(theme::INK),
            Space::new().width(Fill),
        ]
        .spacing(12)
        .align_y(Center);
        if !self.status.is_empty() {
            let is_err = self.status.contains("失败") || self.status.contains("无效");
            header_row = header_row.push(
                container(text(&self.status).size(12))
                    .padding(Padding::from([4, 10]))
                    .style(if is_err {
                        theme::status_banner_warn
                    } else {
                        theme::status_banner
                    }),
            );
        }

        let main_col = column![
            header_row,
            scrollable(body)
                .width(Fill)
                .height(Fill)
                .direction(theme::slim_scrollbar_dir())
                .style(theme::scrollable),
        ]
        .spacing(16)
        .width(Fill)
        .height(Fill);

        let main_body = container(main_col)
            .width(Fill)
            .height(Fill)
            .padding(Padding {
                top: 2.0,
                right: 18.0,
                bottom: 12.0,
                left: 16.0,
            });
        let main_pane = column![titlebar, main_body].width(Fill).height(Fill);

        row![sidebar, main_pane].width(Fill).height(Fill).into()
    }

    fn view_general_page<'a>(&'a self, c: &'a AppConfig) -> Element<'a, Event> {
        let path = AppConfig::default_path().unwrap_or_default();
        let limit_dirty = self.limit.trim() != c.general.history_limit.to_string();
        let mut limit_ctrl = row![
            text_input("200", &self.limit)
                .style(theme::input)
                .size(13)
                .padding(Padding::from([6, 10]))
                .on_input(Limit)
                .on_submit(SaveLimit)
                .width(88),
        ]
        .spacing(8)
        .align_y(Center);
        if limit_dirty {
            limit_ctrl = limit_ctrl.push(
                button(text("应用").size(12.5))
                    .padding(Padding::from([6, 12]))
                    .style(theme::btn_primary_soft)
                    .on_press(SaveLimit),
            );
        }

        let behavior_group = group_section(
            "基础设置",
            column![
                theme::pref_row(
                    "开机自动启动",
                    Some("登录系统后在后台静默驻留".into()),
                    theme::miuix_switch(self.auto, Auto),
                ),
                theme::card_divider(),
                theme::pref_row(
                    "界面缩放",
                    Some("调整界面与功能栏整体尺寸".into()),
                    theme::segmented_control(
                        &[
                            ("80%", 80u8),
                            ("90%", 90),
                            ("100%", 100),
                            ("110%", 110),
                            ("125%", 125),
                        ],
                        c.general.ui_scale.clamp(75, 150),
                        UiScale,
                    ),
                ),
                theme::card_divider(),
                theme::pref_row(
                    "正文字号",
                    Some("主翻译窗与识字窗的默认阅读字号".into()),
                    theme::segmented_control(
                        &[("小", 15u8), ("标准", 18), ("大", 21), ("特大", 24)],
                        c.general.font_size,
                        FontSize,
                    ),
                ),
                theme::card_divider(),
                theme::pref_row(
                    "历史记录上限",
                    Some("本地保留的最大条数（填 0 关闭记录）".into()),
                    limit_ctrl,
                ),
            ]
            .width(Fill),
        );

        let pin_presets: [&str; 6] = [
            "#1D4ED8", "#0E7490", "#6D28D9", "#C2410C", "#15803D", "#1F1E1B",
        ];
        let active_hex = theme::normalize_hex_rgb(&c.general.pin_shadow_color)
            .unwrap_or_else(|| "#1D4ED8".into());
        let swatches = pin_presets
            .into_iter()
            .fold(row![].spacing(6).align_y(Center), |r, hex| {
                let (cr, cg, cb) = theme::parse_hex_rgb(hex).unwrap_or((0x1D, 0x4E, 0xD8));
                let selected = active_hex.eq_ignore_ascii_case(hex);
                r.push(
                    button(Space::new().width(20).height(20))
                        .padding(0)
                        .style(move |_, status| {
                            let hovered = matches!(status, button::Status::Hovered);
                            button::Style {
                                background: Some(iced::Background::Color(theme::rgba(
                                    cr, cg, cb, 1.0,
                                ))),
                                border: iced::Border {
                                    color: if selected {
                                        theme::PRIMARY
                                    } else if hovered {
                                        theme::SECONDARY
                                    } else {
                                        theme::rgba(0, 0, 0, 0.12)
                                    },
                                    width: if selected { 2.2 } else { 1.0 },
                                    radius: 999.0.into(),
                                },
                                ..Default::default()
                            }
                        })
                        .on_press(PinShadowPreset(hex)),
                )
            });

        let shadow_dirty = match theme::normalize_hex_rgb(&self.pin_shadow_input) {
            Some(norm) => !norm.eq_ignore_ascii_case(&active_hex),
            None => !self.pin_shadow_input.trim().eq_ignore_ascii_case(&c.general.pin_shadow_color.trim()),
        };
        let mut shadow_ctrl = row![
            swatches,
            text_input("#1D4ED8", &self.pin_shadow_input)
                .style(theme::input)
                .size(13)
                .padding(Padding::from([6, 10]))
                .on_input(PinShadowInput)
                .on_submit(SavePinShadow)
                .width(88),
        ]
        .spacing(8)
        .align_y(Center);
        if shadow_dirty {
            shadow_ctrl = shadow_ctrl.push(
                button(text("应用").size(12.5))
                    .padding(Padding::from([6, 12]))
                    .style(theme::btn_primary_soft)
                    .on_press(SavePinShadow),
            );
        }

        let corner_dirty = self.pin_corner_input.trim() != c.general.pin_corner_radius.to_string();
        let stepper = container(
            row![
                button(text("-").size(14))
                    .padding(Padding::from([4, 10]))
                    .style(theme::btn_ghost)
                    .on_press(PinCornerStep(-2)),
                text_input("8", &self.pin_corner_input)
                    .style(theme::input)
                    .size(13)
                    .padding(Padding::from([4, 6]))
                    .on_input(PinCornerInput)
                    .on_submit(SavePinCorner)
                    .width(46),
                text("px").size(12).color(theme::TEXT_MUTED),
                button(text("+").size(14))
                    .padding(Padding::from([4, 10]))
                    .style(theme::btn_ghost)
                    .on_press(PinCornerStep(2)),
            ]
            .spacing(2)
            .align_y(Center),
        )
        .padding(2)
        .style(|_| container::Style {
            background: Some(iced::Background::Color(theme::CONTROL_BG)),
            border: iced::Border {
                color: iced::Color::TRANSPARENT,
                width: 0.0,
                radius: 10.0.into(),
            },
            ..Default::default()
        });
        let mut corner_ctrl = row![stepper].spacing(8).align_y(Center);
        if corner_dirty {
            corner_ctrl = corner_ctrl.push(
                button(text("应用").size(12.5))
                    .padding(Padding::from([6, 12]))
                    .style(theme::btn_primary_soft)
                    .on_press(SavePinCorner),
            );
        }

        let dir_dirty = self.pin_save_dir_input.trim() != c.general.pin_save_dir.trim();
        let mut dir_ctrl = row![
            text_input("默认图片目录/Scano", &self.pin_save_dir_input)
                .style(theme::input)
                .size(13)
                .padding(Padding::from([6, 10]))
                .on_input(PinSaveDirInput)
                .on_submit(SavePinSaveDir)
                .width(196),
        ]
        .spacing(8)
        .align_y(Center);
        if dir_dirty {
            dir_ctrl = dir_ctrl.push(
                button(text("应用").size(12.5))
                    .padding(Padding::from([6, 12]))
                    .style(theme::btn_primary_soft)
                    .on_press(SavePinSaveDir),
            );
        }
        dir_ctrl = dir_ctrl.push(
            button(text("打开").size(12.5))
                .padding(Padding::from([6, 12]))
                .style(theme::btn_secondary)
                .on_press(Open(if c.general.pin_save_dir.trim().is_empty() {
                    crate::pin::default_save_dir()
                } else {
                    PathBuf::from(c.general.pin_save_dir.trim())
                })),
        );

        let pin_group = group_section(
            "贴图",
            column![
                theme::pref_row("焦点阴影颜色", None, shadow_ctrl),
                theme::card_divider(),
                theme::pref_row("贴图圆角", None, corner_ctrl),
                theme::card_divider(),
                theme::pref_row(
                    "默认保存位置",
                    Some("留空则保存到系统图片目录下的 Scano 文件夹".into()),
                    dir_ctrl,
                ),
            ]
            .width(Fill),
        );

        let mut net_col = column![theme::pref_row(
            "代理模式",
            None,
            theme::segmented_control(
                &[
                    ("系统代理", ProxyMode::System),
                    ("直连", ProxyMode::Direct),
                    ("自定义", ProxyMode::Custom),
                ],
                c.general.proxy_mode,
                SetProxyMode,
            ),
        )]
        .width(Fill);
        if c.general.proxy_mode == ProxyMode::Custom {
            let proxy_dirty = self.custom_proxy_input.trim() != c.general.custom_proxy.trim();
            let mut proxy_ctrl = row![
                text_input("http://127.0.0.1:7890", &self.custom_proxy_input)
                    .style(theme::input)
                    .size(13)
                    .padding(Padding::from([6, 10]))
                    .on_input(CustomProxyInput)
                    .on_submit(SaveCustomProxy)
                    .width(216),
            ]
            .spacing(8)
            .align_y(Center);
            if proxy_dirty {
                proxy_ctrl = proxy_ctrl.push(
                    button(text("应用").size(12.5))
                        .padding(Padding::from([6, 12]))
                        .style(theme::btn_primary_soft)
                        .on_press(SaveCustomProxy),
                );
            }
            net_col = net_col
                .push(theme::card_divider())
                .push(theme::pref_row(
                    "代理地址",
                    Some("支持 http:// 或 socks5://".into()),
                    proxy_ctrl,
                ));
        }
        let network_group = group_section("网络代理", net_col);

        let config_dir: PathBuf = path.parent().unwrap_or(&path).into();
        let backup_group = group_section(
            "数据与备份",
            theme::pref_row(
                "配置文件备份",
                Some("导出至主目录 scano-export.toml".into()),
                row![
                    button(text("导出配置").size(12.5))
                        .padding(Padding::from([6, 12]))
                        .style(theme::btn_primary_soft)
                        .on_press(Export(true)),
                    button(text("含密钥导出").size(12.5))
                        .padding(Padding::from([6, 12]))
                        .style(theme::btn_secondary)
                        .on_press(Export(false)),
                    button(text("导入").size(12.5))
                        .padding(Padding::from([6, 12]))
                        .style(theme::btn_secondary)
                        .on_press(Import),
                    button(text("配置目录").size(12.5))
                        .padding(Padding::from([6, 12]))
                        .style(theme::btn_ghost)
                        .on_press(Open(config_dir)),
                ]
                .spacing(6)
                .wrap(),
            ),
        );

        column![behavior_group, pin_group, network_group, backup_group]
            .spacing(18)
            .width(Fill)
            .into()
    }

    fn view_hotkeys_page<'a>(&'a self, c: &'a AppConfig) -> Element<'a, Event> {
        let build_hk_card = |entries: &[(usize, &'a str, &'a str)]| -> Element<'a, Event> {
            let mut rows = column![].width(Fill);
            let last = entries.len().saturating_sub(1);
            for (pos, &(idx, label, value)) in entries.iter().enumerate() {
                let recording = self.recording_hotkey == Some(idx);
                let display = if recording {
                    "请按下快捷键…（Esc 取消）"
                } else if value.is_empty() {
                    "未设置（点击录制）"
                } else {
                    value
                };
                let rec_btn = button(
                    text(display).size(12.5).color(if recording {
                        iced::Color::WHITE
                    } else if value.is_empty() {
                        theme::TEXT_MUTED
                    } else {
                        theme::TEXT_PRIMARY
                    }),
                )
                .width(210)
                .padding(Padding::from([7, 12]))
                .style(if recording {
                    theme::btn_primary
                } else {
                    theme::btn_secondary
                })
                .on_press(StartRecordHotkey(idx));

                let mut trailing = row![rec_btn].spacing(6).align_y(Center);
                if !value.is_empty() {
                    trailing = trailing.push(
                        button(text("清除").size(12))
                            .padding(Padding::from([6, 10]))
                            .style(theme::btn_ghost)
                            .on_press(ClearHotkey(idx)),
                    );
                }
                rows = rows.push(theme::pref_row(label, None, trailing));
                if pos < last {
                    rows = rows.push(theme::card_divider());
                }
            }
            theme::group_card(rows)
        };

        let reset_btn = button(text("恢复默认").size(12))
            .padding(Padding::from([4, 10]))
            .style(theme::btn_ghost)
            .on_press(ResetHotkeys);

        let overlay_entries = [
            (3usize, "翻译后贴图", c.hotkeys.pin_overlay.as_str()),
            (4usize, "转到主窗口", c.hotkeys.to_popup_overlay.as_str()),
        ];

        #[cfg(windows)]
        let col = {
            let global_entries = [
                (0usize, "截图翻译", c.hotkeys.capture_translate.as_str()),
                (1usize, "截图识字", c.hotkeys.capture_ocr.as_str()),
                (2usize, "文本翻译窗口", c.hotkeys.text_popup.as_str()),
            ];
            let global_section = column![
                row![
                    theme::small_title("全局快捷键"),
                    Space::new().width(Fill),
                    reset_btn,
                ]
                .align_y(Center),
                build_hk_card(&global_entries),
            ]
            .spacing(8)
            .width(Fill);
            let overlay_section = column![
                theme::small_title("截图界面快捷键（仅在截图翻译结果悬浮层生效）"),
                build_hk_card(&overlay_entries),
            ]
            .spacing(8)
            .width(Fill);
            column![global_section, overlay_section].spacing(18).width(Fill)
        };

        #[cfg(not(windows))]
        let mut col = {
            let overlay_section = column![
                row![
                    theme::small_title("截图界面快捷键（仅在截图翻译结果悬浮层生效）"),
                    Space::new().width(Fill),
                    reset_btn,
                ]
                .align_y(Center),
                build_hk_card(&overlay_entries),
            ]
            .spacing(8)
            .width(Fill);
            column![overlay_section].spacing(18).width(Fill)
        };
        #[cfg(not(windows))]
        {
            let mut cmd_rows = column![].width(Fill);
            let cmds: Vec<_> = hotkeys::recommended_linux_commands()
                .into_iter()
                .zip([
                    &c.hotkeys.capture_translate,
                    &c.hotkeys.capture_ocr,
                    &c.hotkeys.text_popup,
                ])
                .collect();
            let cmd_last = cmds.len().saturating_sub(1);
            for (pos, ((label, cmd), key)) in cmds.into_iter().enumerate() {
                let key_label = if key.is_empty() {
                    "未设置".to_string()
                } else {
                    key.clone()
                };
                cmd_rows = cmd_rows.push(
                    container(
                        row![
                            text(label).size(14).width(88).color(theme::TEXT_PRIMARY),
                            badge(key_label, theme::badge_neutral),
                            container(
                                text(cmd.clone())
                                    .size(12.5)
                                    .font(Font::MONOSPACE)
                                    .color(theme::TEXT_SECONDARY)
                            )
                            .width(Fill)
                            .padding(Padding::from([6, 10]))
                            .style(theme::card_muted),
                            button(text("复制").size(12.5))
                                .padding(Padding::from([6, 12]))
                                .style(theme::btn_secondary)
                                .on_press(CopyCommand(cmd)),
                        ]
                        .spacing(8)
                        .align_y(Center),
                    )
                    .padding(Padding::from([10, 0])),
                );
                if pos < cmd_last {
                    cmd_rows = cmd_rows.push(theme::card_divider());
                }
            }
            let cmd_section = column![
                theme::small_title("GNOME 自定义快捷键命令"),
                theme::group_card(cmd_rows),
                container(
                    text("在系统设置 → 键盘 → 自定义快捷键中绑定上方命令")
                        .size(12)
                        .color(theme::TEXT_MUTED),
                )
                .padding(Padding {
                    top: 0.0,
                    right: 8.0,
                    bottom: 0.0,
                    left: 12.0,
                }),
            ]
            .spacing(8)
            .width(Fill);

            let portal_section = column![
                theme::small_title("Wayland 权限与 Portal"),
                padded_card(
                    column![
                        text("从应用菜单打开 Scano 并点击「授权 Wayland 截屏权限」一次后，未开终端时直接按快捷键也可静默截图。")
                            .size(12.5)
                            .color(theme::TEXT_SECONDARY),
                        row![
                            button(text("授权 Wayland 截屏权限").size(12.5))
                                .padding(Padding::from([7, 14]))
                                .style(theme::btn_primary)
                                .on_press(AuthorizeScreenshot),
                            button(text("配置 Portal 全局快捷键").size(12.5))
                                .padding(Padding::from([7, 14]))
                                .style(theme::btn_secondary)
                                .on_press(Portal),
                        ]
                        .spacing(8)
                        .wrap(),
                    ]
                    .spacing(12),
                ),
            ]
            .spacing(8)
            .width(Fill);

            col = col.push(cmd_section).push(portal_section);
        }
        col.into()
    }

    fn view_providers_page<'a>(&'a self, c: &'a AppConfig, ocr: bool) -> Element<'a, Event> {
        let mut col = column![].spacing(18).width(Fill);

        if ocr {
            let ocr_opts: Vec<ProfilePick> = c
                .ocr_profiles
                .iter()
                .enumerate()
                .map(|(idx, p)| ProfilePick {
                    idx,
                    label: profile_display_title(&p.id, &format!("{:?}", p.provider), true).0,
                })
                .collect();
            let selected_ocr = c
                .ocr_profiles
                .iter()
                .position(|p| p.id == c.default_ocr_id)
                .and_then(|pos| ocr_opts.get(pos).cloned())
                .or_else(|| ocr_opts.first().cloned());
            if !ocr_opts.is_empty() {
                col = col.push(group_section(
                    "默认识别引擎",
                    theme::pref_row(
                        "默认引擎",
                        None,
                        pick_list(ocr_opts, selected_ocr, |opt| Action(opt.idx, Op::Default))
                            .style(theme::pick_list)
                            .menu_style(theme::menu)
                            .text_size(13)
                            .padding(Padding::from([6, 12]))
                            .width(200),
                    ),
                ));
            }
        } else {
            let shot_opts: Vec<ProfilePick> = c
                .translate_profiles
                .iter()
                .enumerate()
                .map(|(idx, p)| ProfilePick {
                    idx,
                    label: profile_display_title(&p.id, &format!("{:?}", p.provider), false).0,
                })
                .collect();
            let selected_shot = c
                .translate_profiles
                .iter()
                .position(|p| p.id == c.screenshot_default_id)
                .and_then(|pos| shot_opts.get(pos).cloned())
                .or_else(|| shot_opts.first().cloned());

            let popup_opts: Vec<ProfilePick> = c
                .translate_profiles
                .iter()
                .enumerate()
                .filter(|(_, p)| p.provider != T::YoudaoFree)
                .map(|(idx, p)| ProfilePick {
                    idx,
                    label: profile_display_title(&p.id, &format!("{:?}", p.provider), false).0,
                })
                .collect();
            let popup_default_id = c.popup_enabled_ids.first().map(String::as_str);
            let selected_popup = popup_opts
                .iter()
                .find(|opt| Some(c.translate_profiles[opt.idx].id.as_str()) == popup_default_id)
                .cloned()
                .or_else(|| popup_opts.first().cloned());

            if !shot_opts.is_empty() || !popup_opts.is_empty() {
                let mut defaults_col = column![].width(Fill);
                if !shot_opts.is_empty() {
                    defaults_col = defaults_col.push(theme::pref_row(
                        "截图翻译",
                        None,
                        pick_list(shot_opts, selected_shot, |opt| Action(opt.idx, Op::Default))
                            .style(theme::pick_list)
                            .menu_style(theme::menu)
                            .text_size(13)
                            .padding(Padding::from([6, 12]))
                            .width(200),
                    ));
                }
                if !popup_opts.is_empty() {
                    defaults_col = defaults_col
                        .push(theme::card_divider())
                        .push(theme::pref_row(
                            "主窗口翻译",
                            None,
                            pick_list(popup_opts, selected_popup, |opt| Action(opt.idx, Op::Popup))
                                .style(theme::pick_list)
                                .menu_style(theme::menu)
                                .text_size(13)
                                .padding(Padding::from([6, 12]))
                                .width(200),
                        ));
                }
                col = col.push(group_section("默认翻译源", defaults_col));
            }
        }

        let items: Vec<_> = if ocr {
            c.ocr_profiles
                .iter()
                .enumerate()
                .map(|(i, p)| (i, &p.id, format!("{:?}", p.provider)))
                .collect()
        } else {
            c.translate_profiles
                .iter()
                .enumerate()
                .map(|(i, p)| (i, &p.id, format!("{:?}", p.provider)))
                .collect()
        };
        let total = items.len();
        let last_idx = total.saturating_sub(1);

        let mut list_col = column![].width(Fill);
        let can_disable = total > 1;
        let can_drag = total > 1;
        let active_drag_idx = self.dragging.filter(|d| d.ocr == ocr).map(|d| d.index);
        for (pos, (i, name, kind)) in items.into_iter().enumerate() {
            let is_builtin_free = if ocr {
                is_builtin_ocr_free(&c.ocr_profiles[i])
            } else {
                is_builtin_translate_free(&c.translate_profiles[i])
            };
            let is_dragged = active_drag_idx == Some(i);
            let (title, subtitle) = profile_display_title(name, &kind, ocr);

            let mut info = column![text(title).size(14).color(theme::TEXT_PRIMARY)]
                .spacing(2)
                .width(Fill);
            if let Some(sub) = subtitle {
                info = info.push(text(sub).size(12).color(theme::TEXT_MUTED));
            }
            let grip_color = if is_dragged {
                theme::PRIMARY
            } else if can_drag {
                theme::GLYPH
            } else {
                theme::TERTIARY
            };
            let drag_handle_row = row![icon(Icon::Grip, 14.0, grip_color), info]
                .spacing(10)
                .align_y(Center)
                .width(Fill);
            let left_area: Element<'a, Event> = if can_drag {
                mouse_area(drag_handle_row)
                    .on_press(StartDragRow(i))
                    .interaction(if self.dragging.is_some() {
                        mouse::Interaction::Grabbing
                    } else {
                        mouse::Interaction::Grab
                    })
                    .into()
            } else {
                drag_handle_row.into()
            };

            let mut ops = row![].spacing(4).align_y(Center);
            if !ocr && kind != "YoudaoFree" {
                ops = ops.push(
                    button(text("测速").size(12))
                        .padding(Padding::from([4, 9]))
                        .style(theme::btn_secondary)
                        .on_press(Action(i, Op::Probe)),
                );
            }
            if !is_builtin_free {
                ops = ops.push(
                    button(text("编辑").size(12))
                        .padding(Padding::from([4, 9]))
                        .style(theme::btn_secondary)
                        .on_press(Action(i, Op::Edit)),
                );
            }
            ops = ops.push(
                button(text("停用").size(12))
                    .padding(Padding::from([4, 9]))
                    .style(theme::btn_danger)
                    .on_press_maybe(can_disable.then_some(Action(i, Op::Delete))),
            );

            let row_box = container(
                row![left_area, ops]
                    .spacing(12)
                    .align_y(Center)
                    .width(Fill),
            )
            .width(Fill)
            .padding(if is_dragged {
                Padding::from([10, 8])
            } else {
                Padding::from([10, 0])
            });
            let row_el: Element<'a, Event> = if is_dragged {
                row_box
                    .style(|_| container::Style {
                        background: Some(iced::Background::Color(theme::ACCENT_SOFT)),
                        border: iced::Border {
                            color: theme::PRIMARY,
                            width: 1.0,
                            radius: 8.0.into(),
                        },
                        ..Default::default()
                    })
                    .into()
            } else {
                row_box.into()
            };

            list_col = list_col.push(row_el);
            if pos < last_idx {
                list_col = list_col.push(theme::card_divider());
            }
        }

        let list_title = if ocr {
            "识别引擎顺序（按住左侧拖动排序，失败自动回落）"
        } else {
            "已启用翻译源（按住左侧拖动排序，失败按序回落）"
        };
        let mut list_section = column![theme::small_title(list_title), theme::group_card(list_col)]
            .spacing(8)
            .width(Fill);

        if ocr && !crate::pipeline::prefer_local_ocr(c) {
            let tip = if self.local_ocr.ready {
                "提示：本地识别已就绪（支持离线）；低配置电脑建议继续使用云端在线识别。"
            } else {
                "提示：可在「离线能力」下载本地识别模型（支持离线）；低配置电脑建议直接使用云端在线识别。"
            };
            list_section = list_section.push(
                container(text(tip).size(12.5).color(theme::TEXT_SECONDARY))
                    .width(Fill)
                    .padding(Padding::from([10, 14]))
                    .style(theme::card_muted),
            );
        }

        col = col.push(list_section);
        if ocr {
            let mut d_rows: Vec<(String, Option<String>, Element<'a, Event>)> = c
                .disabled_ocr_profiles
                .iter()
                .enumerate()
                .map(|(di, p)| {
                    let (title, sub) =
                        profile_display_title(&p.id, &format!("{:?}", p.provider), true);
                    let actions = row![
                        button(text("启用").size(12))
                            .padding(Padding::from([5, 12]))
                            .style(theme::btn_primary_soft)
                            .on_press(EnableDisabled(di)),
                        button(text("删除").size(12))
                            .padding(Padding::from([5, 12]))
                            .style(theme::btn_danger)
                            .on_press(DeleteDisabled(di)),
                    ]
                    .spacing(6)
                    .align_y(Center);
                    (title, sub, actions.into())
                })
                .collect();
            if !c.ocr_profiles.iter().any(|p| p.provider == O::YoudaoFree) {
                d_rows.push((
                    "有道在线识别".into(),
                    Some("免 Key 内置".into()),
                    button(text("启用").size(12))
                        .padding(Padding::from([5, 12]))
                        .style(theme::btn_primary_soft)
                        .on_press(AddBuiltinYoudaoOcr)
                        .into(),
                ));
            }
            if self.local_ocr.ready && !c.ocr_profiles.iter().any(|p| p.provider == O::LocalOar) {
                d_rows.push((
                    "本地极速识别".into(),
                    Some("本地离线 · 已下载".into()),
                    button(text("启用").size(12))
                        .padding(Padding::from([5, 12]))
                        .style(theme::btn_primary_soft)
                        .on_press(AddLocalOcr)
                        .into(),
                ));
            }
            if !d_rows.is_empty() {
                let d_last = d_rows.len().saturating_sub(1);
                let mut disabled_col = column![].width(Fill);
                for (pos, (title, sub, actions)) in d_rows.into_iter().enumerate() {
                    disabled_col = disabled_col.push(theme::pref_row(title, sub, actions));
                    if pos < d_last {
                        disabled_col = disabled_col.push(theme::card_divider());
                    }
                }
                col = col.push(group_section("已停用识别引擎", disabled_col));
            }
        } else {
            let mut d_rows: Vec<(String, Option<String>, Element<'a, Event>)> = c
                .disabled_translate_profiles
                .iter()
                .enumerate()
                .map(|(di, p)| {
                    let (title, sub) =
                        profile_display_title(&p.id, &format!("{:?}", p.provider), false);
                    let actions = row![
                        button(text("启用").size(12))
                            .padding(Padding::from([5, 12]))
                            .style(theme::btn_primary_soft)
                            .on_press(EnableDisabled(di)),
                        button(text("删除").size(12))
                            .padding(Padding::from([5, 12]))
                            .style(theme::btn_danger)
                            .on_press(DeleteDisabled(di)),
                    ]
                    .spacing(6)
                    .align_y(Center);
                    (title, sub, actions.into())
                })
                .collect();
            for (id, kind) in BUILTIN_FREE_TRANSLATORS {
                if !c.translate_profiles.iter().any(|p| p.provider == kind) {
                    let clean = translate_provider_label(&format!("{kind:?}"))
                        .trim_end_matches(" (免 Key)")
                        .to_owned();
                    d_rows.push((
                        clean,
                        Some("免 Key 内置".into()),
                        button(text("启用").size(12))
                            .padding(Padding::from([5, 12]))
                            .style(theme::btn_primary_soft)
                            .on_press(AddQuickFree(id, kind))
                            .into(),
                    ));
                }
            }
            if !d_rows.is_empty() {
                let d_last = d_rows.len().saturating_sub(1);
                let mut disabled_col = column![].width(Fill);
                for (pos, (title, sub, actions)) in d_rows.into_iter().enumerate() {
                    disabled_col = disabled_col.push(theme::pref_row(title, sub, actions));
                    if pos < d_last {
                        disabled_col = disabled_col.push(theme::card_divider());
                    }
                }
                col = col.push(group_section("已停用翻译源", disabled_col));
            }
        }

        let f = &self.form;
        let kinds: Vec<ProviderOption> = if ocr {
            OCR.iter()
                .map(|k| ProviderOption(format!("{k:?}"), true))
                .collect()
        } else {
            let providers: &[T] = if f.is_llm { &LLM } else { &TRADITIONAL };
            providers
                .iter()
                .map(|k| ProviderOption(format!("{k:?}"), false))
                .collect()
        };
        let selected_kind = Some(ProviderOption(f.kind.clone(), ocr));

        let form_header_title = if f.editing.is_some() {
            if ocr { "编辑识别引擎" } else { "编辑翻译服务" }
        } else if ocr {
            "添加识别引擎"
        } else {
            "添加自定义翻译服务"
        };
        let show_reset = f.editing.is_some()
            || !f.name.trim().is_empty()
            || !f.url.trim().is_empty()
            || !f.model.trim().is_empty()
            || !f.key.trim().is_empty();

        let mut form_header = row![
            theme::small_title(form_header_title),
            Space::new().width(Fill),
        ]
        .align_y(Center);
        if show_reset {
            form_header = form_header.push(
                button(text("重置表单").size(12))
                    .padding(Padding::from([4, 10]))
                    .style(theme::btn_ghost)
                    .on_press(New),
            );
        }

        let mut form_col = column![].spacing(12).width(Fill);
        if !ocr {
            form_col = form_col.push(theme::segmented_control(
                &[("传统翻译 API", false), ("大模型 (LLM)", true)],
                f.is_llm,
                TranslateCategory,
            ));
        }
        form_col = form_col.push(
            row![
                column![
                    text("显示名称").size(12.5).color(theme::TEXT_SECONDARY),
                    text_input("例如：DeepL / OpenAI", &f.name)
                        .style(theme::input)
                        .size(13)
                        .padding(Padding::from([8, 12]))
                        .on_input(|s| Input(Field::Name, s))
                        .width(Fill),
                ]
                .spacing(6)
                .width(Fill),
                column![
                    text("服务类型").size(12.5).color(theme::TEXT_SECONDARY),
                    pick_list(kinds, selected_kind, |opt| Provider(opt.0))
                        .style(theme::pick_list)
                        .menu_style(theme::menu)
                        .text_size(13)
                        .padding(Padding::from([8, 12]))
                        .width(240),
                ]
                .spacing(6),
            ]
            .spacing(12)
            .align_y(Center),
        );

        if !ocr && f.is_llm {
            form_col = form_col
                .push(
                    row![
                        column![
                            text("接口地址 (Base URL)").size(12.5).color(theme::TEXT_SECONDARY),
                            text_input("https://api.openai.com/v1", &f.url)
                                .style(theme::input)
                                .size(13)
                                .padding(Padding::from([8, 12]))
                                .on_input(|s| Input(Field::Url, s))
                                .width(Fill),
                        ]
                        .spacing(6)
                        .width(Fill),
                        column![
                            text("模型名称 (Model)").size(12.5).color(theme::TEXT_SECONDARY),
                            text_input("例如：gpt-4o-mini / qwen2.5:3b", &f.model)
                                .style(theme::input)
                                .size(13)
                                .padding(Padding::from([8, 12]))
                                .on_input(|s| Input(Field::Model, s))
                                .width(Fill),
                        ]
                        .spacing(6)
                        .width(Fill),
                    ]
                    .spacing(12),
                )
                .push(
                    column![
                        text("系统提示词（支持 {from} / {to} 占位符）")
                            .size(12.5)
                            .color(theme::TEXT_SECONDARY),
                        text_input("留空使用默认提示词", &f.prompt)
                            .style(theme::input)
                            .size(13)
                            .padding(Padding::from([8, 12]))
                            .on_input(|s| Input(Field::Prompt, s)),
                    ]
                    .spacing(6),
                );
        }

        if !f.kind.ends_with("Free") && !f.kind.starts_with("Local") {
            let eye_icon = if f.show_key { Icon::EyeOff } else { Icon::Eye };
            let eye_tip = if f.show_key { "隐藏密钥" } else { "显示密钥" };
            let toggle_btn = theme::tip(
                button(
                    container(icon(eye_icon, 15.0, theme::GLYPH))
                        .width(Fill)
                        .height(Fill)
                        .center_x(Fill)
                        .center_y(Fill),
                )
                .width(Length::Fixed(34.0))
                .height(Length::Fixed(34.0))
                .padding(0)
                .style(theme::btn_secondary)
                .on_press(ToggleShowKey),
                eye_tip,
                iced::widget::tooltip::Position::Top,
                4.0,
            );
            form_col = form_col.push(
                column![
                    text("API 密钥（双凭据填 ID:Secret）")
                        .size(12.5)
                        .color(theme::TEXT_SECONDARY),
                    row![
                        text_input("请输入密钥", &f.key)
                            .style(theme::input)
                            .size(13)
                            .padding(Padding::from([8, 12]))
                            .secure(!f.show_key)
                            .on_input(|s| Input(Field::Key, s))
                            .width(Fill),
                        toggle_btn,
                    ]
                    .spacing(8)
                    .align_y(Center),
                ]
                .spacing(6),
            );
        }
        form_col = form_col.push(row![
            button(text("保存配置").size(13))
                .padding(Padding::from([8, 18]))
                .style(theme::btn_primary)
                .on_press(Save),
        ]);

        col.push(column![form_header, padded_card(form_col)].spacing(8).width(Fill))
            .into()
    }

    fn view_offline_page<'a>(&'a self, c: &'a AppConfig) -> Element<'a, Event> {
        let local_is_default = crate::pipeline::prefer_local_ocr(c);
        let ocr_badge = if self.local_ocr.ready {
            let size_mb = self.local_ocr.total_bytes as f64 / (1024.0 * 1024.0);
            if self.local_ocr.needs_update {
                badge(format!("有新版可更新 · {size_mb:.1} MB"), theme::badge_warn)
            } else if local_is_default {
                badge(format!("已启用 · {size_mb:.1} MB"), theme::badge_success)
            } else {
                badge(format!("已下载 · {size_mb:.1} MB"), theme::badge_accent)
            }
        } else {
            badge("未下载".into(), theme::badge_warn)
        };

        let mut ocr_meta = column![
            text("本地识别无需联网、支持离线使用。")
                .size(13.5)
                .color(theme::TEXT_PRIMARY),
            text("识别速度取决于本机性能，低配置电脑建议直接使用云端在线识别。")
                .size(12.5)
                .color(theme::TEXT_SECONDARY),
        ]
        .spacing(6);
        if self.local_ocr.ready {
            if self.local_ocr.needs_update {
                ocr_meta = ocr_meta.push(
                    text("检测到旧版识别模型，更新至最新版可显著提升识别速度与排版精度。")
                        .size(12.5)
                        .color(theme::WARN),
                );
            }
            if let Some(active) = scano_ocr::active_ocr_backend() {
                ocr_meta = ocr_meta.push(
                    row![
                        badge(
                            if active.gpu_accelerated { "GPU 加速" } else { "CPU 模式" }.into(),
                            if active.gpu_accelerated {
                                theme::badge_success
                            } else {
                                theme::badge_warn
                            },
                        ),
                        text(active.label).size(12.5).color(theme::TEXT_PRIMARY),
                    ]
                    .spacing(8)
                    .align_y(Center),
                );
            } else {
                ocr_meta = ocr_meta.push(
                    text(format!(
                        "预期加速：{}（首次本地识别后显示实际是否开启 GPU 加速）",
                        friendly_accelerator_label(&self.local_ocr.accelerator)
                    ))
                    .size(12.5)
                    .color(theme::TEXT_MUTED),
                );
            }
        } else {
            ocr_meta = ocr_meta.push(
                text("支持国内高速镜像一键下载，无需代理（约 90 MB）。")
                    .size(12.5)
                    .color(theme::TEXT_MUTED),
            );
        }

        let mut ocr_actions = row![].spacing(8);
        if !self.local_ocr.ready {
            ocr_actions = ocr_actions.push(
                button(
                    text(if self.downloading_ocr {
                        "下载中…"
                    } else {
                        "下载本地识别模型"
                    })
                    .size(12.5),
                )
                .padding(Padding::from([7, 14]))
                .style(theme::btn_primary)
                .on_press_maybe((!self.downloading_ocr).then_some(DownloadOcr)),
            );
        } else {
            if self.local_ocr.needs_update {
                ocr_actions = ocr_actions.push(
                    button(
                        text(if self.downloading_ocr {
                            "更新中…"
                        } else {
                            "更新本地识别模型"
                        })
                        .size(12.5),
                    )
                    .padding(Padding::from([7, 14]))
                    .style(theme::btn_primary)
                    .on_press_maybe((!self.downloading_ocr).then_some(DownloadOcr)),
                );
            }
            if !local_is_default {
                ocr_actions = ocr_actions.push(
                    button(text("设为默认识别").size(12.5))
                        .padding(Padding::from([7, 14]))
                        .style(if self.local_ocr.needs_update {
                            theme::btn_secondary
                        } else {
                            theme::btn_primary
                        })
                        .on_press(AddLocalOcr),
                );
            }
            if !self.local_ocr.needs_update {
                ocr_actions = ocr_actions.push(
                    button(
                        text(if self.downloading_ocr {
                            "下载中…"
                        } else {
                            "重新下载"
                        })
                        .size(12.5),
                    )
                    .padding(Padding::from([7, 14]))
                    .style(theme::btn_secondary)
                    .on_press_maybe((!self.downloading_ocr).then_some(DownloadOcr)),
                );
            }
            ocr_actions = ocr_actions.push(
                button(text("清理模型").size(12.5))
                    .padding(Padding::from([7, 14]))
                    .style(theme::btn_danger)
                    .on_press_maybe((!self.downloading_ocr).then_some(ClearOcr)),
            );
        }

        let ocr_section = column![
            row![
                theme::small_title("本地极速识别"),
                Space::new().width(Fill),
                ocr_badge,
            ]
            .align_y(Center),
            padded_card(column![ocr_meta, ocr_actions.wrap()].spacing(14)),
        ]
        .spacing(8)
        .width(Fill);

        let ecdict_path = scano_translate::default_ecdict_path();
        let ecdict_ready = ecdict_path.as_ref().is_some_and(|p| p.is_file());
        let ecdict_badge = if ecdict_ready {
            badge("已就绪".into(), theme::badge_success)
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
        let ecdict_section = column![
            row![
                theme::small_title("离线英汉词典 (ECDICT)"),
                Space::new().width(Fill),
                ecdict_badge,
            ]
            .align_y(Center),
            padded_card(
                column![
                    text("将开源 ECDICT SQLite 词库文件 stardict.db 放入下方路径后即可 0ms 离线查词（含音标、四六级/雅思标签、词形变化）。")
                        .size(12.5)
                        .color(theme::TEXT_SECONDARY),
                    container(
                        text(format!("词库路径：{ecdict_path_str}"))
                            .size(12)
                            .font(Font::MONOSPACE)
                            .color(theme::TEXT_SECONDARY),
                    )
                    .width(Fill)
                    .padding(Padding::from([8, 12]))
                    .style(theme::card_muted),
                    row![
                        button(text("打开词库目录").size(12.5))
                            .padding(Padding::from([7, 14]))
                            .style(theme::btn_secondary)
                            .on_press(Open(ecdict_dir)),
                        button(text("刷新状态").size(12.5))
                            .padding(Padding::from([7, 14]))
                            .style(theme::btn_ghost)
                            .on_press(RefreshOffline),
                    ]
                    .spacing(8),
                ]
                .spacing(12),
            ),
        ]
        .spacing(8)
        .width(Fill);

        column![ocr_section, ecdict_section]
            .spacing(18)
            .width(Fill)
            .into()
    }

    fn view_history_page(&self) -> Element<'_, Event> {
        let results = self.history.search(&self.query);
        let top_row = row![
            text_input("搜索原文或译文…", &self.query)
                .style(theme::input_on_canvas)
                .size(13.5)
                .padding(Padding::from([9, 14]))
                .on_input(Search)
                .width(Fill),
            text(format!("{} 条", results.len()))
                .size(12.5)
                .color(theme::TEXT_MUTED),
            button(text("清空全部").size(12.5))
                .padding(Padding::from([7, 12]))
                .style(theme::btn_danger)
                .on_press(Clear),
        ]
        .spacing(10)
        .align_y(Center);

        let content: Element<'_, Event> = if results.is_empty() {
            padded_card(
                container(
                    text("暂无匹配的翻译历史记录。")
                        .size(14)
                        .color(theme::TEXT_SECONDARY),
                )
                .width(Fill)
                .padding(Padding::from([24, 0]))
                .center_x(Fill),
            )
        } else {
            theme::history_list(
                &results,
                78,
                96,
                self.hovered_history,
                None::<fn(String) -> Event>,
                DeleteHistory,
                HoverHistory,
            )
        };

        column![top_row, content, container(text("")).height(16)]
            .spacing(12)
            .width(Fill)
            .into()
    }

    fn view_about_page(&self) -> Element<'_, Event> {
        let about_card = container(
            column![
                row![
                    text("Scano")
                        .size(theme::BRAND_LARGE_SIZE)
                        .font(theme::ui_semibold())
                        .color(theme::INK),
                    badge(format!("v{}", env!("CARGO_PKG_VERSION")), theme::badge_accent),
                ]
                .spacing(10)
                .align_y(Center),
                text("跨平台原位截图翻译与浮窗查词工具")
                    .size(13.5)
                    .color(theme::TEXT_SECONDARY),
                theme::card_divider(),
                row![
                    button(text("打开数据目录").size(12.5))
                        .padding(Padding::from([7, 14]))
                        .style(theme::btn_secondary)
                        .on_press(Open(data())),
                ],
            ]
            .spacing(14),
        )
        .max_width(520)
        .width(Fill)
        .padding(24)
        .style(theme::card);

        container(about_card).width(Fill).center_x(Fill).into()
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
        fn delete(&mut self, k: &str) -> io::Result<()> {
            self.0.remove(k);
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
        for code in [Code::KeyT, Code::KeyP, Code::KeyE, Code::Enter] {
            for idx in 0..3 {
                assert_eq!(format_recorded_hotkey(code, Modifiers::empty(), idx), None);
            }
            assert!(format_recorded_hotkey(code, Modifiers::empty(), 3).is_some());
            assert!(format_recorded_hotkey(code, Modifiers::empty(), 4).is_some());
        }
        assert_eq!(format_recorded_hotkey(Code::Enter, Modifiers::CTRL, 3).as_deref(), Some("Ctrl+Enter"));
        assert_eq!(format_recorded_hotkey(Code::KeyE, Modifiers::CTRL, 4).as_deref(), Some("Ctrl+E"));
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
        let _ = s.update(StartRecordHotkey(4), &mut cfg, Ok(path.clone()));
        s.record_hotkey(Physical::Code(Code::KeyE), Modifiers::empty(), &mut cfg, Ok(path.clone()));
        assert_eq!(AppConfig::load(&path).unwrap().hotkeys.to_popup_overlay, "E");
        assert!(!s.is_recording_hotkey());
        let _ = s.update(ClearHotkey(3), &mut cfg, Ok(path.clone()));
        assert!(cfg.hotkeys.pin_overlay.is_empty());
        let _ = s.update(ClearHotkey(4), &mut cfg, Ok(path.clone()));
        assert!(cfg.hotkeys.to_popup_overlay.is_empty());
        let _ = s.update(ResetHotkeys, &mut cfg, Ok(path.clone()));
        assert_eq!(cfg.hotkeys.pin_overlay, "Ctrl+W");
        assert_eq!(cfg.hotkeys.to_popup_overlay, "Ctrl+E");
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
        s.form.url = "https://api.example.com/v1".into();
        s.form.model = "gpt-4o-mini".into();
        s.form.key = "sk-test".into();
        s.form.prompt = "custom".into();
        let _ = s.apply(Save, &mut cfg, Ok(path.clone()), &mut keys).unwrap();
        let i = cfg.translate_profiles.len() - 1;
        let _ = s.apply(Action(i, Op::Edit), &mut cfg, Ok(path.clone()), &mut keys).unwrap();
        assert!(s.form.is_llm);
        assert_eq!(s.form.prompt, "custom");
        assert_eq!(s.form.key, "sk-test");
        assert!(!s.form.show_key);
        let _ = s.apply(ToggleShowKey, &mut cfg, Ok(path.clone()), &mut keys).unwrap();
        assert!(s.form.show_key);
        let _ = s.apply(TranslateCategory(false), &mut cfg, Ok(path.clone()), &mut keys).unwrap();
        assert!(s.form.url.is_empty() && s.form.model.is_empty() && s.form.prompt.is_empty());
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
                capturing_since: None,
                maximized: Default::default(),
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
        let base = app.cfg.translate_profiles.len();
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
        send(Action(base + 1, Op::Up));
        send(Action(base, Op::Default));
        send(Action(base, Op::Popup));
        send(Action(base, Op::Edit));
        send(Input(Field::Name, "renamed".into()));
        send(Save);
        send(Action(base, Op::Down));
        send(Action(base, Op::Delete));
        drop(send);
        assert_eq!(app.cfg.screenshot_default_id,"renamed");
        assert_eq!(app.cfg.popup_enabled_ids.last().unwrap(),"renamed");
        assert_eq!(app.cfg.translate_profiles.len(), base + 1);
        assert_eq!(app.cfg.disabled_translate_profiles.len(), 1);
        assert_eq!(app.cfg.disabled_translate_profiles[0].id, "one");
        assert_eq!(split_prompt(&app.cfg.translate_profiles[base]).1,"custom");
        assert_eq!(keys.0["translate/renamed"],"private-two");
        assert_eq!(keys.0["translate/one"],"private-one");
        assert!(!fs::read_to_string(&path).unwrap().contains("private-"));
        let _ = s.apply(EnableDisabled(0), &mut app.cfg, Ok(path.clone()), &mut keys).unwrap();
        assert_eq!(app.cfg.translate_profiles.len(), base + 2);
        assert!(app.cfg.disabled_translate_profiles.is_empty());
        let _ = s.apply(Action(base + 1, Op::Delete), &mut app.cfg, Ok(path.clone()), &mut keys).unwrap();
        let _ = s.apply(DeleteDisabled(0), &mut app.cfg, Ok(path.clone()), &mut keys).unwrap();
        assert!(app.cfg.disabled_translate_profiles.is_empty());
        assert!(!keys.0.contains_key("translate/one"));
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
        let disabled = &cfg.disabled_ocr_profiles;
        let default = &mut cfg.default_ocr_id;
        upsert(list, disabled, default, &OCR, &form, "ocr", &mut keys).unwrap();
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
        let disabled = &cfg.disabled_translate_profiles;
        let default = &mut cfg.screenshot_default_id;
        upsert(list, disabled, default, &TRANS, &form, "translate", &mut keys).unwrap();
        form.editing = Some(form.name.clone());
        form.kind = "OpenAiCompat".into();
        form.url = "https://example.com".into();
        form.model = "test".into();
        form.key.clear();
        assert!(upsert(list, disabled, default, &TRANS, &form, "translate", &mut keys).is_err());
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

        let _ = s.apply(AddLocalOcr, &mut cfg, Ok(path.clone()), &mut keys).unwrap();
        assert!(cfg.ocr_profiles.iter().any(|p| p.id == "local-oar" && p.provider == O::LocalOar));
        let count_ocr = cfg.ocr_profiles.len();
        let _ = s.apply(AddLocalOcr, &mut cfg, Ok(path.clone()), &mut keys).unwrap();
        assert_eq!(cfg.ocr_profiles.len(), count_ocr);

        let _ = fs::remove_file(path);
    }

    #[test]
    fn quick_add_free_providers_and_chinese_labels() {
        assert_eq!(ocr_provider_label("YoudaoFree"), "有道在线识别");
        assert_eq!(ocr_provider_label("LocalOar"), "本地极速识别");
        assert_eq!(
            profile_display_title("local-oar", "LocalOar", true),
            ("本地极速识别".into(), Some("本地离线 · 仅支持中/英/日".into()))
        );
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

        // Drag-to-reorder swaps adjacent entries live and resets state on release.
        let before_first = cfg.translate_profiles[0].id.clone();
        let before_second = cfg.translate_profiles[1].id.clone();
        let _ = s.apply(StartDragRow(0), &mut cfg, Ok(path.clone()), &mut keys).unwrap();
        assert!(s.is_dragging());
        s.drag_move(100.0, &mut cfg);
        s.drag_move(132.0, &mut cfg);
        assert_eq!(cfg.translate_profiles[0].id, before_second);
        assert_eq!(cfg.translate_profiles[1].id, before_first);
        s.drag_end(&cfg, Ok(path.clone()));
        assert!(!s.is_dragging());
        assert_eq!(AppConfig::load(&path).unwrap().translate_profiles[0].id, before_second);

        // BilibiliFree allows optional model and requires no API key.
        let mut list = cfg.translate_profiles.clone();
        let mut default = cfg.screenshot_default_id.clone();
        let form = Form {
            name: "bili-9b".into(),
            kind: "BilibiliFree".into(),
            model: "index-mt-9b".into(),
            ..Default::default()
        };
        upsert(&mut list, &cfg.disabled_translate_profiles, &mut default, &TRANS, &form, "translate", &mut keys).unwrap();
        let bili = list.iter().find(|p| p.id == "bili-9b").unwrap();
        assert_eq!(bili.provider, T::BilibiliFree);
        assert_eq!(bili.model.as_deref(), Some("index-mt-9b"));
        assert!(keys.0.is_empty());

        for kind in [
            T::BilibiliFree,
            T::MicrosoftFree,
            T::YandexFree,
        ] {
            let profile = TranslateProfile::new("test-free", kind);
            assert_eq!(crate::pipeline::secret(&profile).unwrap(), None);
        }

        let _ = fs::remove_file(path);
    }
}
