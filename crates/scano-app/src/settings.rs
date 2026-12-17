use iced::{
    Element, Fill, Task,
    widget::{
        button, checkbox, column, row, scrollable, text, text_input, pick_list,
    },
};
use scano_core::{config::*, history::HistoryStore};
use scano_platform::{autostart, desktop, hotkeys, secrets::SystemSecretStore};
use std::{fs, io, path::PathBuf, sync::Arc};
use TranslateProviderKind as T;
use OcrProviderKind as O;

const PAGES: [&str; 7] =
    ["常规", "快捷键", "翻译源", "OCR", "离线模型", "历史",
            "关于"];
const TRANS: [T; 11] =
    [T::GoogleFree, T::BingFree, T::YoudaoFree, T::OpenAiCompat, T::DeepL,
            T::YoudaoCloud, T::Baidu, T::Tencent, T::Aliyun, T::LocalLlama,
            T::LocalNmt];
const OCR: [O; 5] =
    [O::YoudaoFree, O::YoudaoCloud, O::Baidu, O::Tencent, O::LocalOar];

#[derive(Clone,Debug)]
pub enum Event {
    Page(usize),
    Auto(bool),
    Limit(String),
    SaveLimit,
    Open(PathBuf),
    Export(bool),
    Import,
    CopyCommand(String),
    Portal,
    AuthorizeScreenshot,
    Search(String),
    Clear,
    Action(usize, Op),
    New,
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
}
#[derive(Clone,Copy,Debug)]
pub enum Op { Up, Down, Default, Popup, Delete, Edit, Probe, }
#[derive(Clone,Copy,Debug)]
pub enum Field { Name, Url, Model, Prompt, Key, }
use Event::*;

#[derive(Default)]
struct Form {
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
    auto: bool,
    form: Form,
    status: String,
    history: HistoryStore,
    query: String,
    pub cleared: bool,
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
        profile.model = Some(model.into());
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
fn provider_label(kind: &str) -> &str {
    match kind {
        "YoudaoFree" => "有道免 Key",
        "YoudaoCloud" => "有道智云",
        "Baidu" => "百度",
        "Tencent" => "腾讯云",
        "Aliyun" => "阿里云",
        "LocalOar" => "本地离线 OCR (PP-OCR)",
        "GoogleFree" => "Google 翻译",
        "BingFree" => "必应（国内直连）",
        "OpenAiCompat" => "OpenAI 兼容 LLM",
        "DeepL" => "DeepL",
        "LocalLlama" => "本地大模型 (Ollama / llama.cpp)",
        "LocalNmt" => "本地轻量翻译 (NMT)",
        other => other,
    }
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
    if f.kind == "OpenAiCompat" {
        if p.endpoint.is_none() || p.model.is_none() {
            return Err("请填写 Base URL 和 Model".into())
        }
        if !f.prompt.is_empty() {
            p.model.as_mut().unwrap().push_str(&format!("\n{}",f.prompt))
        }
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
            auto: autostart::is_autostart_enabled(),
            form: Form::default(),
            status: String::new(),
            history: HistoryStore::default(),
            query: String::new(),
            cleared: false,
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
        self.form =
            Form {
                kind: if self.page == 3 {
                        "YoudaoFree"
                    } else { "GoogleFree" }.into(),
                ..Default::default()
            }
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
                self.reset();
                self.status.clear();
                if i == 4 {
                    self.refresh_offline();
                } else if i == 5 {
                    self.history =
                        HistoryStore::load(HistoryStore::default_history_path()?)?
                }
            }
            Auto(on) => { c.general.autostart = on; save = true }
            Limit(s) => self.limit = s,
            SaveLimit => {
                c.general.history_limit =
                    self.limit.trim().parse().map_err(|_|
                                "请输入非负整数")?;
                save = true
            }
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
            Search(s) => self.query = s,
            Clear => {
                HistoryStore::default().save(HistoryStore::default_history_path()?)?;
                self.history.clear();
                self.cleared = true;
                self.status = "历史已清空".into()
            }
            Status(s) => self.status = s,
            New => self.reset(),
            Provider(k) => f.kind = k,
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
                        editing: Some(name.clone()),
                        name,
                        kind,
                        url: url.unwrap_or_default(),
                        model: model.unwrap_or_default(),
                        prompt,
                        key: String::new(),
                    };
            }
            Action(i, Op::Probe) => {
                let (p, _) = split_prompt(&c.translate_profiles[i]);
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
                    if matches!(op,Op::Popup|Op::Delete) {
                        let enabled = c.popup_enabled_ids.contains(&id);
                        c.popup_enabled_ids.retain(|v| v != &id);
                        if matches!(op,Op::Popup) && !enabled {
                            c.popup_enabled_ids.push(id)
                        }
                    }
                    modify(&mut c.translate_profiles,
                            &mut c.screenshot_default_id, i, op)?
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
    pub fn view<'a>(&'a self, c: &'a AppConfig) -> Element<'a, Event> {
        let mut nav = column![text("Scano").size(24)].spacing(10).width(126);
        for (i, label) in PAGES.iter().enumerate() {
            nav =
                nav.push(button(*label).width(Fill).style(if self.page == i {
                                button::primary
                            } else { button::secondary }).on_press(Page(i)))
        }
        let path = AppConfig::default_path().unwrap_or_default();
        let mut body = column![].spacing(12).padding(4);
        match self.page {
            0 => {
                body =
                    body.push(checkbox(self.auto).label("开机自启").on_toggle(Auto)).push(row![text("历史记录上限"),text_input("条数",&self.limit).on_input(Limit).width(120),button("保存").on_press(SaveLimit)].spacing(10)).push(text(path.display().to_string())).push(button("打开目录").on_press(Open(path.parent().unwrap_or(&path).into()))).push(text(format!("导入 / 导出路径：{}",backup().display()))).push(row![button("导出配置（脱敏）").on_press(Export(true)),button("导出（含明文 Key）").on_press(Export(false)),button("导入配置").on_press(Import)].spacing(6)).push(text("导出会覆盖备份，导入会替换当前配置。请仅导入可信文件。").size(14))
            }
            1 => {
                body =
                    body.push(text("Linux GNOME · 在自定义快捷键中绑定以下命令"));
                for (((_, cmd), key), label) in
                    hotkeys::recommended_linux_commands().into_iter().zip([&c.hotkeys.capture_translate,
                                    &c.hotkeys.capture_ocr,
                                    &c.hotkeys.text_popup]).zip(["截图翻译", "截图 OCR",
                                "文本浮窗"]) {
                    body =
                        body.push(row![text(label).width(96),text(if
                                    key.is_empty(){"未设置"}else{key}).width(Fill),text(cmd).width(155),button("复制").on_press(CopyCommand(cmd.into()))].spacing(6))
                }
                body = body
                    .push(row![
                        button("授权 Wayland 截屏权限").on_press(AuthorizeScreenshot),
                        button("尝试注册 Portal 快捷键").on_press(Portal),
                    ].spacing(8))
                    .push(text("提示：从应用菜单打开 Scano 并点击「授权 Wayland 截屏权限」一次后，未开终端时直接按快捷键也可静默截图。").size(14))
            }
            2 | 3 => {
                let ocr = self.page == 3;
                let items: Vec<_> =
                    if ocr {
                        c.ocr_profiles.iter().map(|p|
                                    (&p.id, format!("{:?}",p.provider),
                                        p.id == c.default_ocr_id)).collect()
                    } else {
                        c.translate_profiles.iter().map(|p|
                                    (&p.id, format!("{:?}",p.provider),
                                        p.id == c.screenshot_default_id)).collect()
                    };
                body =
                    body.push(text("默认源优先，失败后按列表顺序回落").size(14));
                if !ocr {
                    body =
                        body.push(text("并排源全部取消时，浮窗恢复 Google 和 Bing。").size(14))
                }
                for (i, (name, kind, default)) in
                    items.into_iter().enumerate() {
                    let mut line =
                        row![text(format!("{name} · {}", provider_label(&kind))).width(Fill),button("上移").on_press(Action(i,Op::Up)),button("下移").on_press(Action(i,Op::Down)),button(if
                                default{"已默认"}else if
                                ocr{"设默认"}else{"截图默认源"}).on_press_maybe((!default).then_some(Action(i,Op::Default)))].spacing(5);
                    line =
                        line.push(button("编辑").on_press(Action(i,
                                        Op::Edit))).push(button("删除").on_press(Action(i,
                                    Op::Delete)));
                    body = body.push(line);
                    if !ocr {
                        body =
                            body.push(row![checkbox(c.popup_enabled_ids.contains(name)).label("浮窗并排源").on_toggle(move
                                        |_|Action(i,Op::Popup)),button("测试").on_press(Action(i,Op::Probe))].spacing(16))
                    }
                }
                let f = &self.form;
                let kinds: Vec<String> =
                    if ocr {
                        OCR.iter().map(|k| format!("{k:?}")).collect()
                    } else { TRANS.iter().map(|k| format!("{k:?}")).collect() };
                body =
                    body.push(row![text(if
                                f.editing.is_some(){"编辑配置"}else{"新增配置"}).size(20).width(Fill),button("新增").on_press(New)]).push(row![text_input("名称（唯一）",&f.name).on_input(|s|Input(Field::Name,s)),pick_list(kinds,Some(f.kind.clone()),Provider)].spacing(8));
                if !ocr {
                    body =
                        body.push(row![text_input("Base URL",&f.url).on_input(|s|Input(Field::Url,s)),text_input("Model",&f.model).on_input(|s|Input(Field::Model,s))].spacing(8)).push(text_input("自定义 Prompt（OpenAI 兼容）",
                                    &f.prompt).on_input(|s| Input(Field::Prompt, s)))
                }
                body =
                    body.push(text_input("API Key · 双凭据用 ID:Secret · 留空保留原密钥",
                                        &f.key).secure(true).on_input(|s|
                                    Input(Field::Key,
                                        s))).push(button("保存配置").on_press(Save))
            }
            4 => {
                let dir = data().join("models");
                let ocr_summary = if self.local_ocr.ready {
                    format!(
                        "状态：已就绪 · 已占 {:.1} MB",
                        self.local_ocr.total_bytes as f64 / (1024.0 * 1024.0)
                    )
                } else {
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
                    format!("状态：未就绪 · 缺失：{}", missing.join("、"))
                };
                let dylib = self
                    .local_ocr
                    .dylib_path
                    .as_ref()
                    .map_or_else(|| "未找到".into(), |p| p.display().to_string());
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
                body = body
                    .push(text("本地 OCR · oar-ocr / PP-OCRv5 ONNX").size(18))
                    .push(text(ocr_summary).size(14))
                    .push(text(format!("ONNX Runtime：{dylib}")).size(14))
                    .push(text(format!("OCR 目录：{}", self.local_ocr.models_dir.display())).size(14))
                    .push(
                        row![
                            button(if self.downloading_ocr {
                                "下载中…"
                            } else {
                                "下载离线 OCR 模型"
                            })
                            .on_press_maybe((!self.downloading_ocr).then_some(DownloadOcr)),
                            button("清理 OCR 模型")
                                .on_press_maybe((!self.downloading_ocr).then_some(ClearOcr)),
                            button("添加本地 OCR 源").on_press(AddLocalOcr)
                        ]
                        .spacing(6)
                        .wrap(),
                    )
                    .push(text("本地翻译 · llama-server / Ollama / 轻量 NMT").size(18))
                    .push(text(format!("llama-server：{llama_bin}")).size(14))
                    .push(text(format!("ollama：{ollama_bin}")).size(14))
                    .push(text(format!("独显 Vulkan ICD：{vulkan_icd}")).size(14))
                    .push(text(format!("LLM 目录：{}", self.local_llm.models_dir.display())).size(14));
                if self.local_llm.gguf_models.is_empty() {
                    body = body.push(text("已扫描 GGUF：无（可将 .gguf 放入 LLM 目录）").size(14));
                } else {
                    let names: Vec<String> = self
                        .local_llm
                        .gguf_models
                        .iter()
                        .map(|p| {
                            p.file_name()
                                .map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into_owned())
                        })
                        .collect();
                    body = body.push(
                        text(format!("已扫描 GGUF（{} 个）：{}", names.len(), names.join("、")))
                            .size(14),
                    );
                }
                body = body.push(
                    row![
                        button("添加本地 Ollama 源").on_press(AddLocalOllama),
                        button("添加托管 llama-server 源").on_press(AddManagedLlama),
                        button("刷新状态").on_press(RefreshOffline),
                        button("打开模型目录").on_press(Open(dir))
                    ]
                    .spacing(6)
                    .wrap(),
                );
            }
            5 => {
                body =
                    body.push(text(format!("浮窗翻译历史 · {} 条",self.history.entries.len()))).push(text(HistoryStore::default_history_path().unwrap_or_default().display().to_string())).push(row![text_input("搜索原文或译文",&self.query).on_input(Search),button("清空历史").on_press(Clear)].spacing(8));
                for h in self.history.search(&self.query) {
                    body = body.push(text(&h.source_text));
                    for r in &h.results {
                        body =
                            body.push(text(format!("{} · {}",r.provider_name,r.translated_text)).size(14))
                    }
                }
            }
            _ =>
                body =
                    body.push(text(concat!("Scano ",env!("CARGO_PKG_VERSION"))).size(26)).push(text("纯 Rust + iced 0.14")).push(text(format!("配置文件：{}",path.display()))).push(text(format!("数据目录：{}",data().display()))),
        }
        row![nav,column![text(PAGES[self.page]).size(24),scrollable(body).height(Fill),text(&self.status).size(14)].spacing(10).width(Fill)].spacing(20).padding(20).into()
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
    fn independent_profiles_and_live_config() {
        let mut app =
            App {
                windows: HashMap::new(),
                geometry: Default::default(),
                clipboard: None,
                cfg: Arc::default(),
                capturing: false,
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
            send(Provider("OpenAiCompat".into()));
            for (field, value) in
                [(Field::Name, name), (Field::Url, "https://example.com"),
                        (Field::Model, "model"), (Field::Prompt, "custom"),
                        (Field::Key, &format!("private-{name}"))] {
                send(Input(field, value.into()))
            }
            send(Save)
        }
        send(Action(4, Op::Up));
        send(Action(3, Op::Default));
        send(Action(3, Op::Popup));
        send(Action(3, Op::Edit));
        send(Input(Field::Name, "renamed".into()));
        send(Save);
        send(Action(3, Op::Down));
        send(Action(3, Op::Delete));
        assert_eq!(app.cfg.screenshot_default_id,"renamed");
        assert_eq!(app.cfg.popup_enabled_ids.last().unwrap(),"renamed");
        assert_eq!(app.cfg.translate_profiles.len(),4);
        assert_eq!(split_prompt(&app.cfg.translate_profiles[3]).1,"custom");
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
}
