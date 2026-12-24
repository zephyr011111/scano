use crate::{
    icons::{Icon, bar_btn, icon, window_controls},
    theme::{self, Tide},
};
use iced::{
    Alignment, Background, Border, Center, Color, Element, Fill, Length, Padding, Point, Size,
    Task,
    widget::{
        button, column, container, mouse_area, responsive, row, scrollable, stack,
        text, text_editor, text_input, tooltip,
    },
    window,
};
use scano_core::{
    config::AppConfig,
    history::*,
    lang::{clean_dict_query, is_dict_query, smart_target_lang},
};
use scano_platform::{clipboard::SystemClipboard, tts};
use scano_translate::{
    DictEntry, DictSource, EdgeTtsClient, TranslateRequest, TranslateResponse, lookup_dict,
};
use std::{fmt, sync::Arc, time::{Duration, SystemTime, UNIX_EPOCH}};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetLang {
    Auto,
    ZhHans,
    ZhHant,
    En,
    Ja,
    Ko,
    Fr,
    De,
    Es,
    Ru,
    Pt,
    It,
    Ar,
    Th,
    Vi,
    Id,
    Nl,
    Tr,
    Hi,
}

const TARGET_LANGS: [TargetLang; 19] = [
    TargetLang::Auto,
    TargetLang::ZhHans,
    TargetLang::ZhHant,
    TargetLang::En,
    TargetLang::Ja,
    TargetLang::Ko,
    TargetLang::Fr,
    TargetLang::De,
    TargetLang::Es,
    TargetLang::Ru,
    TargetLang::Pt,
    TargetLang::It,
    TargetLang::Ar,
    TargetLang::Th,
    TargetLang::Vi,
    TargetLang::Id,
    TargetLang::Nl,
    TargetLang::Tr,
    TargetLang::Hi,
];

impl TargetLang {
    fn from_code(code: Option<&str>) -> Self {
        match code.map(str::trim).unwrap_or("") {
            "zh-CHS" | "zh-Hans" | "zh-CN" | "zh" => Self::ZhHans,
            "zh-CHT" | "zh-Hant" | "zh-TW" | "zh-HK" => Self::ZhHant,
            "en" | "en-US" | "en-GB" => Self::En,
            "ja" | "ja-JP" => Self::Ja,
            "ko" | "ko-KR" => Self::Ko,
            "fr" | "fr-FR" => Self::Fr,
            "de" | "de-DE" => Self::De,
            "es" | "es-ES" => Self::Es,
            "ru" | "ru-RU" => Self::Ru,
            "pt" | "pt-BR" | "pt-PT" => Self::Pt,
            "it" | "it-IT" => Self::It,
            "ar" => Self::Ar,
            "th" => Self::Th,
            "vi" => Self::Vi,
            "id" => Self::Id,
            "nl" => Self::Nl,
            "tr" => Self::Tr,
            "hi" => Self::Hi,
            _ => Self::Auto,
        }
    }

    fn code(self) -> Option<&'static str> {
        match self {
            Self::Auto => None,
            Self::ZhHans => Some("zh-CHS"),
            Self::ZhHant => Some("zh-CHT"),
            Self::En => Some("en"),
            Self::Ja => Some("ja"),
            Self::Ko => Some("ko"),
            Self::Fr => Some("fr"),
            Self::De => Some("de"),
            Self::Es => Some("es"),
            Self::Ru => Some("ru"),
            Self::Pt => Some("pt"),
            Self::It => Some("it"),
            Self::Ar => Some("ar"),
            Self::Th => Some("th"),
            Self::Vi => Some("vi"),
            Self::Id => Some("id"),
            Self::Nl => Some("nl"),
            Self::Tr => Some("tr"),
            Self::Hi => Some("hi"),
        }
    }
}

impl fmt::Display for TargetLang {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Auto => f.write_str("自动选择"),
            Self::ZhHans => f.write_str("中文（简体）"),
            Self::ZhHant => f.write_str("中文（繁体）"),
            Self::En => f.write_str("英语"),
            Self::Ja => f.write_str("日语"),
            Self::Ko => f.write_str("韩语"),
            Self::Fr => f.write_str("法语"),
            Self::De => f.write_str("德语"),
            Self::Es => f.write_str("西班牙语"),
            Self::Ru => f.write_str("俄语"),
            Self::Pt => f.write_str("葡萄牙语"),
            Self::It => f.write_str("意大利语"),
            Self::Ar => f.write_str("阿拉伯语"),
            Self::Th => f.write_str("泰语"),
            Self::Vi => f.write_str("越南语"),
            Self::Id => f.write_str("印尼语"),
            Self::Nl => f.write_str("荷兰语"),
            Self::Tr => f.write_str("土耳其语"),
            Self::Hi => f.write_str("印地语"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SourceLang(pub TargetLang);

const SOURCE_LANGS: [SourceLang; 19] = [
    SourceLang(TargetLang::Auto),
    SourceLang(TargetLang::ZhHans),
    SourceLang(TargetLang::ZhHant),
    SourceLang(TargetLang::En),
    SourceLang(TargetLang::Ja),
    SourceLang(TargetLang::Ko),
    SourceLang(TargetLang::Fr),
    SourceLang(TargetLang::De),
    SourceLang(TargetLang::Es),
    SourceLang(TargetLang::Ru),
    SourceLang(TargetLang::Pt),
    SourceLang(TargetLang::It),
    SourceLang(TargetLang::Ar),
    SourceLang(TargetLang::Th),
    SourceLang(TargetLang::Vi),
    SourceLang(TargetLang::Id),
    SourceLang(TargetLang::Nl),
    SourceLang(TargetLang::Tr),
    SourceLang(TargetLang::Hi),
];

impl fmt::Display for SourceLang {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            TargetLang::Auto => f.write_str("自动检测"),
            other => fmt::Display::fmt(&other, f),
        }
    }
}

fn lang_label(code: &str) -> &str {
    match code.trim() {
        "zh-CHS" | "zh-Hans" | "zh-CN" | "zh" => "中文（简体）",
        "zh-CHT" | "zh-Hant" | "zh-TW" | "zh-HK" => "中文（繁体）",
        "en" | "en-US" | "en-GB" => "英语",
        "ja" | "ja-JP" => "日语",
        "ko" | "ko-KR" => "韩语",
        "fr" | "fr-FR" => "法语",
        "de" | "de-DE" => "德语",
        "es" | "es-ES" => "西班牙语",
        "ru" | "ru-RU" => "俄语",
        "pt" | "pt-BR" | "pt-PT" => "葡萄牙语",
        "it" | "it-IT" => "意大利语",
        "ar" => "阿拉伯语",
        "th" => "泰语",
        "vi" => "越南语",
        "id" => "印尼语",
        "nl" => "荷兰语",
        "tr" => "土耳其语",
        "hi" => "印地语",
        "auto" | "" => "自动检测",
        other => other,
    }
}

/// Short human-friendly Chinese engine label for overlay toolbars and badges.
pub fn source_short_label(id: &str) -> &str {
    match id.trim() {
        "volcengine" => "火山",
        "bing" => "必应",
        "google" => "Google",
        "youdao" => "有道截图",
        "youdao_web" => "有道网页",
        "bilibili" => "B站",
        "deepl" => "DeepL",
        other if !other.is_empty() => other,
        _ => "自动",
    }
}

fn source_display_name(profile: &scano_core::config::TranslateProfile) -> String {
    use scano_core::config::TranslateProviderKind as K;
    match (profile.id.as_str(), profile.provider) {
        ("volcengine", K::VolcengineFree) => "火山翻译".into(),
        ("bing", K::BingFree) => "必应翻译".into(),
        ("google", K::GoogleFree) => "Google 翻译".into(),
        ("youdao_web", K::YoudaoWebFree) => "有道翻译".into(),
        ("bilibili", K::BilibiliFree) => "哔哩哔哩".into(),
        (id, _) => id.to_string(),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceOption {
    pub id: String,
    pub label: String,
}

impl fmt::Display for SourceOption {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.label)
    }
}

fn editor_style(_: &iced::Theme, _: text_editor::Status) -> text_editor::Style {
    text_editor::Style {
        background: Background::Color(Color::TRANSPARENT),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 0.0.into(),
        },
        placeholder: theme::TERTIARY,
        value: theme::INK,
        selection: theme::rgba(157, 185, 220, 0.42),
    }
}

#[derive(Default)]
pub struct Geometry {
    pub size: Option<Size>,
    pub position: Option<Point>,
}

impl Geometry {
    pub fn settings(&self) -> window::Settings {
        window::Settings {
            #[cfg(target_os = "linux")]
            platform_specific: window::settings::PlatformSpecific {
                application_id: "scano".into(),
                ..Default::default()
            },
            size: self.size.unwrap_or(Size::new(980., 560.)),
            min_size: Some(Size::new(620., 420.)),
            position: self.position.map_or(window::Position::Centered, window::Position::Specific),
            decorations: false,
            transparent: theme::uses_custom_window_chrome(),
            level: window::Level::Normal,
            icon: crate::app_window_icon(),
            ..Default::default()
        }
    }
}

#[derive(Clone, Debug)]
pub enum Event {
    Blur, Move(Point), Close, Pin, History, Clear, ClearInput, Search(String),
    CaptureTranslate, CaptureOcr, OpenSettings,
    DragWindow, MinimizeWindow, MaximizeWindow, ShowWindowMenu,
    Edit(text_editor::Action), FocusInput, Prefill(String), SelectSourceLang(SourceLang), SelectTarget(TargetLang), Swap,
    SelectSource(SourceOption), NextSource, RetryCurrent, CycleDictSource, ToggleMenu(Option<OpenMenu>),
    #[allow(dead_code)]
    Fold(usize), Copy(String), ClearFeedback(u64),
    Speak(String, String, String, Option<String>),
    SpeakDone(String),
    SplitStart,
    SplitMove(f32),
    #[allow(dead_code)]
    SplitEnd,
    SplitReset,
    Start(u64),
    Translation(u64, usize, Result<Arc<TranslateResponse>, String>),
    Dictionary(u64, Result<Arc<DictEntry>, String>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenMenu {
    SourceLang,
    TargetLang,
    Provider,
}

enum Status<T> {
    Loading,
    Ready(Arc<T>),
    Error(String),
}

impl<T> From<Result<Arc<T>,String>> for Status<T> {
    fn from(result: Result<Arc<T>,String>) -> Self {
        match result {
            Ok(value) => Self::Ready(value),
            Err(e) => Self::Error(e),
        }
    }
}

struct Card {
    id: String,
    folded: bool,
    status: Status<TranslateResponse>,
}

pub struct PopupState {
    pub pinned: bool,
    editor: text_editor::Content,
    translation_seq: u64,
    dictionary_seq: u64,
    source: Option<String>,
    target: Option<String>,
    active_source_id: Option<String>,
    cards: Vec<Card>,
    dict: Option<Status<DictEntry>>,
    dict_source: DictSource,
    history: HistoryStore,
    cleared_at: Option<u64>,
    show_history: bool,
    search: String,
    speaking_key: Option<String>,
    feedback: Option<(u64, String)>,
    feedback_seq: u64,
    split_ratio: Option<f32>,
    pub dragging_split: bool,
    open_menu: Option<OpenMenu>,
}

impl Default for PopupState {
    fn default() -> Self {
        Self {
            pinned: false,
            editor: text_editor::Content::new(),
            translation_seq: 0,
            dictionary_seq: 0,
            source: None,
            target: None,
            active_source_id: None,
            cards: Vec::new(),
            dict: None,
            dict_source: DictSource::Auto,
            history: HistoryStore::default(),
            cleared_at: None,
            show_history: false,
            search: String::new(),
            speaking_key: None,
            feedback: None,
            feedback_seq: 0,
            split_ratio: None,
            dragging_split: false,
            open_menu: None,
        }
    }
}

fn dict_source_label(src: DictSource) -> &'static str {
    match src {
        DictSource::Auto => "自动",
        DictSource::Cambridge => "剑桥",
        DictSource::Youdao => "有道",
        DictSource::Ecdict => "ECDICT 离线",
    }
}

fn next_dict_source(src: DictSource) -> DictSource {
    match src {
        DictSource::Auto => DictSource::Cambridge,
        DictSource::Cambridge => DictSource::Youdao,
        DictSource::Youdao => DictSource::Ecdict,
        DictSource::Ecdict => DictSource::Auto,
    }
}

fn source_lang(input: &str) -> &'static str {
    if input.chars().any(|c| ('\u{3040}'..='\u{30ff}').contains(&c)) { "ja" }
    else if input.chars().any(|c| ('\u{ac00}'..='\u{d7af}').contains(&c)) { "ko" }
    else if input.chars().any(|c| ('\u{0400}'..='\u{04ff}').contains(&c)) { "ru" }
    else if smart_target_lang(input,None) == "en" { "zh-CHS" }
    else { "en" }
}

async fn fetch_audio(url: &str) -> Option<Vec<u8>> {
    const MAX_BYTES: usize = 2 * 1024 * 1024;
    let client = scano_translate::apply_proxy(
        reqwest::Client::builder().timeout(Duration::from_secs(6)),
    )
    .build()
    .ok()?;
    let mut resp = client.get(url).send().await.ok()?.error_for_status().ok()?;
    if resp.content_length().is_some_and(|n| n > MAX_BYTES as u64) {
        return None;
    }
    let mut buf = Vec::new();
    while let Some(chunk) = resp.chunk().await.ok()? {
        if buf.len() + chunk.len() > MAX_BYTES {
            return None;
        }
        buf.extend_from_slice(&chunk);
    }
    (!buf.is_empty()).then_some(buf)
}

async fn speak(value: String, lang: String, url: Option<String>) {
    if let Some(url) = url
        && let Some(bytes) = fetch_audio(&url).await
        && tts::play_audio_bytes(&bytes).await.is_ok()
    {
        return;
    }
    // Primary: direct Microsoft Edge Read Aloud neural TTS (77 languages, keyless).
    if let Ok(bytes) = EdgeTtsClient::synthesize(&value, &lang).await
        && !bytes.is_empty()
        && tts::play_audio_bytes(&bytes).await.is_ok()
    {
        return;
    }
    // Secondary: Bing web TTS fallback.
    if let Ok(bing) = crate::pipeline::cached_bing_raw()
        && let Ok(bytes) = bing.synthesize(&value, &lang).await
        && !bytes.is_empty()
        && tts::play_audio_bytes(&bytes).await.is_ok()
    {
        return;
    }
    if let Err(e) = tts::speak_text(&value, &lang).await {
        eprintln!("{e}")
    }
}

impl PopupState {
    pub fn new() -> Self {
        let history = HistoryStore::default_history_path().and_then(HistoryStore::load)
            .inspect_err(|e| eprintln!("读取历史失败 {e}")).unwrap_or_default();
        Self { history, ..Default::default() }
    }

    fn primary(&self) -> Option<&TranslateResponse> {
        self.cards.iter().find_map(|card| match &card.status {
            Status::Ready(r) => Some(r.as_ref()),
            _ => None,
        })
    }

    fn invalidate(&mut self) {
        self.translation_seq += 1;
        self.dictionary_seq += 1;
        self.cards.clear();
        self.dict = None;
    }

    fn invalidate_translation_only(&mut self) {
        self.translation_seq += 1;
        self.cards.clear();
    }

    fn available_sources(cfg: &AppConfig) -> Vec<SourceOption> {
        let mut list: Vec<SourceOption> = cfg
            .translate_profiles
            .iter()
            .filter(|p| p.provider != scano_core::config::TranslateProviderKind::YoudaoFree)
            .map(|p| SourceOption {
                id: p.id.clone(),
                label: source_display_name(p),
            })
            .collect();
        if list.is_empty() {
            let defaults = AppConfig::default();
            list = defaults
                .translate_profiles
                .iter()
                .filter(|p| p.provider != scano_core::config::TranslateProviderKind::YoudaoFree)
                .map(|p| SourceOption {
                    id: p.id.clone(),
                    label: source_display_name(p),
                })
                .collect();
        }
        list
    }

    fn resolve_source(&self, cfg: &AppConfig) -> Option<SourceOption> {
        let list = Self::available_sources(cfg);
        if let Some(id) = &self.active_source_id
            && let Some(found) = list.iter().find(|s| s.id == *id)
        {
            return Some(found.clone());
        }
        for preferred in &cfg.popup_enabled_ids {
            if let Some(found) = list.iter().find(|s| s.id == *preferred) {
                return Some(found.clone());
            }
        }
        list.into_iter().next()
    }

    fn start(&mut self, cfg: &AppConfig) -> Task<Event> {
        self.start_inner(cfg, true)
    }

    fn start_inner(&mut self, cfg: &AppConfig, include_dict: bool) -> Task<Event> {
        let t_seq = self.translation_seq;
        let d_seq = self.dictionary_seq;
        let input = self.editor.text().trim().to_owned();
        if input.is_empty() { return Task::none() }
        let request = TranslateRequest {
            from: self.source.clone().unwrap_or_else(|| "auto".into()),
            to: smart_target_lang(&input,self.target.as_deref()),
            texts: vec![input.clone()],
        };
        let mut tasks = vec![];
        if include_dict && is_dict_query(&input) {
            self.dict = Some(Status::Loading);
            let d_source = self.dict_source;
            let dict_word = clean_dict_query(&input).to_owned();
            tasks.push(Task::perform(
                async move { lookup_dict(&dict_word, d_source).await },
                move |r| Event::Dictionary(d_seq, r.map(Arc::new).map_err(|e| e.to_string())),
            ));
        }
        let Some(chosen) = self.resolve_source(cfg) else {
            return Task::batch(tasks);
        };
        self.active_source_id = Some(chosen.id.clone());
        let defaults = AppConfig::default();
        let profile = cfg
            .translate_profiles
            .iter()
            .find(|p| p.id == chosen.id)
            .or_else(|| defaults.translate_profiles.iter().find(|p| p.id == chosen.id))
            .cloned();
        self.cards.clear();
        self.cards.push(Card {
            id: chosen.id.clone(),
            folded: false,
            status: Status::Loading,
        });
        let req = request;
        tasks.push(Task::perform(
            async move {
                let profile = profile.ok_or("找不到翻译源")?;
                let id = profile.id.clone();
                let engine = tokio::task::spawn_blocking(move || crate::pipeline::engine(&profile))
                    .await
                    .map_err(|e| e.to_string())?
                    .map_err(|e| e.to_string())?;
                let mut response = engine.translate(&req).await.map_err(|e| e.to_string())?;
                if response.translations.join("").trim().is_empty() {
                    return Err("空译文".into());
                }
                response.provider_id = id;
                Ok(Arc::new(response))
            },
            move |r| Event::Translation(t_seq, 0, r),
        ));
        Task::batch(tasks)
    }

    pub fn clear_history(&mut self) {
        self.cleared_at = Some(self.translation_seq);
        self.history.clear();
    }

    fn save(&self) {
        if let Err(e) = HistoryStore::default_history_path().and_then(|p| self.history.save(p)) {
            eprintln!("保存历史失败 {e}")
        }
    }

    // Replace the matching head as more sources finish, even if the window closes early.
    fn record(&mut self, limit: usize) {
        if self.cleared_at == Some(self.translation_seq) { return }
        let mut results = vec![];
        for card in &self.cards {
            if let Status::Ready(r) = &card.status {
                results.push(HistoryResultItem {
                    provider_id: card.id.clone(), provider_name: r.provider_name.clone(),
                    translated_text: r.translations.join("\n"),
                });
            }
        }
        if let Some(Status::Ready(d)) = &self.dict {
            results.push(HistoryResultItem {
                provider_id: "youdao-dict".into(), provider_name: "有道词典".into(),
                translated_text: d.definitions.iter().map(|(p,v)| format!("{p} {v}"))
                    .collect::<Vec<_>>().join("\n"),
            });
        }
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
        let input = self.editor.text().trim().to_owned();
        self.history.push(HistoryEntry {
            id: now.as_micros() as u64, timestamp_secs: now.as_secs(),
            source_lang: self.primary().and_then(|r| r.detected_source_lang.clone())
                .unwrap_or_else(|| "auto".into()),
            target_lang: smart_target_lang(&input,self.target.as_deref()),
            is_dict: self.dict.is_some(), source_text: input, results,
        },limit);
        self.save();
    }

    pub fn update(&mut self, event: Event, cfg: &AppConfig, clipboard: &mut Option<SystemClipboard>) -> Task<Event> {
        use Event::*;
        match event {
            Edit(action) => {
                let edit = action.is_edit();
                self.editor.perform(action);
                if edit {
                    self.invalidate();
                    let seq = self.translation_seq;
                    return Task::perform(async { tokio::time::sleep(Duration::from_millis(350)).await },
                        move |_| Start(seq))
                }
            }
            FocusInput => return iced::widget::operation::focus("popup-input"),
            Start(seq) if seq == self.translation_seq => return self.start(cfg),
            Prefill(value) => {
                self.editor = text_editor::Content::with_text(&value);
                self.show_history = false;
                self.invalidate();
                return self.start(cfg)
            }
            Swap => {
                if let Some(r) = self.primary() {
                    let value = r.translations.join("\n");
                    let prev_target = self.target.clone();
                    let detected = r
                        .detected_source_lang
                        .clone()
                        .filter(|s| !s.is_empty() && s != "auto");
                    let next_target = self
                        .source
                        .clone()
                        .or(detected)
                        .unwrap_or_else(|| source_lang(&self.editor.text()).into());
                    self.source = prev_target;
                    self.target = Some(next_target);
                    return self.update(Prefill(value), cfg, clipboard);
                } else if self.source.is_some() || self.target.is_some() {
                    std::mem::swap(&mut self.source, &mut self.target);
                    if !self.editor.text().trim().is_empty() {
                        self.invalidate();
                        return self.start(cfg);
                    }
                }
            }
            SelectSourceLang(lang) => {
                self.open_menu = None;
                self.source = lang.0.code().map(str::to_owned);
                if !self.editor.text().trim().is_empty() {
                    self.invalidate();
                    return self.start(cfg);
                }
            }
            SelectTarget(lang) => {
                self.open_menu = None;
                self.target = lang.code().map(str::to_owned);
                if !self.editor.text().trim().is_empty() {
                    self.invalidate();
                    return self.start(cfg);
                }
            }
            SelectSource(src) => {
                self.open_menu = None;
                self.active_source_id = Some(src.id);
                if !self.editor.text().trim().is_empty() {
                    self.invalidate_translation_only();
                    return self.start_inner(cfg, self.dict.is_none());
                }
            }
            ToggleMenu(menu) => {
                self.open_menu = if self.open_menu == menu { None } else { menu };
            }
            NextSource => {
                let list = Self::available_sources(cfg);
                if !list.is_empty() {
                    let cur = self.resolve_source(cfg).map(|s| s.id);
                    let pos = cur
                        .as_deref()
                        .and_then(|id| list.iter().position(|s| s.id == id))
                        .unwrap_or(0);
                    let next = &list[(pos + 1) % list.len()];
                    self.active_source_id = Some(next.id.clone());
                    if !self.editor.text().trim().is_empty() {
                        self.invalidate_translation_only();
                        return self.start_inner(cfg, self.dict.is_none());
                    }
                }
            }
            RetryCurrent => {
                if !self.editor.text().trim().is_empty() {
                    self.invalidate_translation_only();
                    return self.start_inner(cfg, self.dict.is_none());
                }
            }
            CycleDictSource => {
                self.dict_source = next_dict_source(self.dict_source);
                let input = self.editor.text().trim().to_owned();
                if is_dict_query(&input) {
                    self.dictionary_seq += 1;
                    let d_seq = self.dictionary_seq;
                    let d_source = self.dict_source;
                    let dict_word = clean_dict_query(&input).to_owned();
                    self.dict = Some(Status::Loading);
                    return Task::perform(
                        async move { lookup_dict(&dict_word, d_source).await },
                        move |r| Event::Dictionary(d_seq, r.map(Arc::new).map_err(|e| e.to_string())),
                    );
                }
            }
            ClearInput => {
                self.editor = text_editor::Content::new();
                self.invalidate();
            }
            Translation(seq, i, result) if seq == self.translation_seq => {
                let ok = result.is_ok();
                if let Some(card) = self.cards.get_mut(i) {
                    card.status = result.into();
                    if ok {
                        self.record(cfg.general.history_limit)
                    }
                }
            }
            Dictionary(seq, result) if seq == self.dictionary_seq => {
                let ok = result.is_ok();
                self.dict = Some(result.into());
                if ok {
                    self.record(cfg.general.history_limit)
                }
            }
            Speak(key, value, lang, url) => {
                if self.speaking_key.as_deref() == Some(key.as_str()) {
                    self.speaking_key = None;
                    return Task::future(tts::stop()).discard();
                }
                self.speaking_key = Some(key.clone());
                return Task::perform(speak(value, lang, url), move |()| Event::SpeakDone(key));
            }
            SpeakDone(key) => {
                if self.speaking_key.as_deref() == Some(key.as_str()) {
                    self.speaking_key = None;
                }
            }
            SplitStart => self.dragging_split = true,
            SplitMove(ratio) => {
                if self.dragging_split {
                    self.split_ratio = Some(ratio.clamp(0.25, 0.75));
                }
            }
            SplitEnd => self.dragging_split = false,
            SplitReset => {
                self.split_ratio = None;
                self.dragging_split = false;
            }
            Copy(value) => {
                self.feedback_seq += 1;
                let fseq = self.feedback_seq;
                let msg = match clipboard {
                    Some(c) => match c.set_text(value) {
                        Ok(()) => "已复制译文".to_string(),
                        Err(e) => {
                            eprintln!("{e}");
                            "无法访问剪贴板，请重试".to_string()
                        }
                    },
                    None => "无法访问剪贴板，请重试".to_string(),
                };
                self.feedback = Some((fseq, msg));
                return Task::perform(
                    async {
                        tokio::time::sleep(Duration::from_millis(1500)).await;
                    },
                    move |()| ClearFeedback(fseq),
                );
            }
            ClearFeedback(fseq) => {
                if self.feedback.as_ref().is_some_and(|(s, _)| *s == fseq) {
                    self.feedback = None;
                }
            }
            Fold(i) => if let Some(c) = self.cards.get_mut(i) { c.folded = !c.folded },
            Pin => self.pinned = !self.pinned,
            History => self.show_history = !self.show_history,
            Search(query) => self.search = query,
            Clear => {
                self.clear_history();
                self.save()
            }
            _ => (),
        }
        Task::none()
    }

    pub fn view(&self, cfg: &AppConfig, font_size: u8) -> Element<'_, Event> {
        use Event::*;
        let body_sz = font_size.clamp(14, 26) as f32;
        let sub_sz = (body_sz - 2.0).max(14.0);
        let title_sz = (body_sz + 8.0).min(30.0);
        let input = self.editor.text();
        let trimmed = input.trim();
        let has_input = !trimmed.is_empty();
        let char_count = input.chars().count();
        let target = smart_target_lang(&input, self.target.as_deref());
        let selected_source_lang = SourceLang(TargetLang::from_code(self.source.as_deref()));
        let selected_target = TargetLang::from_code(self.target.as_deref());
        let sources = Self::available_sources(cfg);
        let selected_source = self.resolve_source(cfg);
        let next_source_tip: Option<String> = if sources.len() > 1 {
            let cur_idx = selected_source
                .as_ref()
                .and_then(|cur| sources.iter().position(|s| s.id == cur.id))
                .unwrap_or(0);
            Some(format!("切换到 {}", sources[(cur_idx + 1) % sources.len()].label))
        } else {
            None
        };
        let detected_engine = self
            .primary()
            .and_then(|r| r.detected_source_lang.as_deref())
            .filter(|s| !s.is_empty() && *s != "auto");
        let speak_src_lang = self
            .source
            .as_deref()
            .or(detected_engine)
            .unwrap_or_else(|| source_lang(&input))
            .to_string();
        let detected_hint = if self.source.is_none() {
            detected_engine.map(|code| format!("· {}", lang_label(code)))
        } else {
            None
        };
        let trans_loading = self.cards.iter().any(|c| matches!(c.status, Status::Loading));
        let dict_loading = matches!(self.dict, Some(Status::Loading));
        let trans_error = self.cards.iter().any(|c| matches!(c.status, Status::Error(_)));
        let primary_text = self.primary().map(|r| r.translations.join("\n"));

        let h_divider = || container(text("")).width(Fill).height(1).style(theme::divider);
        let v_divider = || container(text("")).width(1).height(Fill).style(theme::v_divider_fade);
        fn tip<'a>(el: Element<'a, Event>, label: &'static str) -> Element<'a, Event> {
            tooltip(
                el,
                container(text(label).size(11).color(theme::FLOAT_TEXT))
                    .padding(Padding::from([3, 7]))
                    .style(theme::tooltip_box),
                tooltip::Position::Bottom,
            )
            .gap(6)
            .into()
        }
        fn tip_top<'a>(el: Element<'a, Event>, label: &'static str) -> Element<'a, Event> {
            tooltip(
                el,
                container(text(label).size(11).color(theme::FLOAT_TEXT))
                    .padding(Padding::from([3, 7]))
                    .style(theme::tooltip_box),
                tooltip::Position::Top,
            )
            .gap(8)
            .into()
        }

        let drag_space = || {
            mouse_area(container(text("")).width(Fill).height(Fill))
                .on_press(DragWindow)
                .on_double_click(MaximizeWindow)
                .on_right_press(ShowWindowMenu)
        };
        let win_ctrls = |with_sep: bool| {
            window_controls(MinimizeWindow, MaximizeWindow, Close, with_sep)
        };

        // ── History View (Ivory Tide browsing surface) ──────────────────────
        if self.show_history {
            let titlebar = row![
                tip(bar_btn(Icon::Close, 17.0, theme::GLYPH, Some(History)).into(), "返回翻译"),
                drag_space(),
                win_ctrls(false),
            ]
            .spacing(4)
            .height(46)
            .padding(Padding {
                top: 8.0,
                right: 12.0,
                bottom: 0.0,
                left: 16.0,
            })
            .align_y(Center);

            let matches = self.history.search(&self.search);
            let title_block = row![
                column![
                    text("历史记录")
                        .size(title_sz)
                        .font(theme::ui_semibold())
                        .color(theme::INK),
                    text(format!("{} 条记录", matches.len()))
                        .size(13.5)
                        .color(theme::SECONDARY),
                ]
                .spacing(4)
                .width(Fill),
                button(text("清空全部").size(13).color(theme::SECONDARY))
                    .padding(Padding::from([6, 12]))
                    .style(theme::btn_ghost)
                    .on_press(Clear),
            ]
            .align_y(Alignment::End);

            let search_bar = text_input("搜索原文或译文…", &self.search)
                .size(14)
                .padding(Padding::from([9, 12]))
                .style(theme::input)
                .on_input(Search);

            let mut entries = column![].width(Fill);
            if matches.is_empty() {
                entries = entries.push(
                    container(
                        text("还没有保存的翻译记录。")
                            .size(sub_sz)
                            .color(theme::SECONDARY),
                    )
                    .width(Fill)
                    .padding(Padding::from([40, 0])),
                );
            } else {
                let slivers = [Tide::Listening, Tide::Speaking, Tide::Idle];
                for (i, h) in matches.iter().enumerate() {
                    let src_clean: String = h
                        .source_text
                        .split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" ");
                    let src_line = if src_clean.chars().count() > 72 {
                        format!("{}…", src_clean.chars().take(72).collect::<String>())
                    } else {
                        src_clean
                    };
                    let preview = h
                        .results
                        .first()
                        .map(|r| {
                            let flat: String = r
                                .translated_text
                                .split_whitespace()
                                .collect::<Vec<_>>()
                                .join(" ");
                            let clipped = if flat.chars().count() > 86 {
                                format!("{}…", flat.chars().take(86).collect::<String>())
                            } else {
                                flat
                            };
                            format!("{} · {}", r.provider_name, clipped)
                        })
                        .unwrap_or_default();
                    let sliver = container(text(""))
                        .width(3)
                        .height(34)
                        .style(theme::tide_sliver(slivers[i % 3]));
                    let mut text_col = column![
                        text(src_line)
                            .size(theme::HISTORY_ITEM_SIZE)
                            .color(theme::INK),
                    ]
                    .spacing(4)
                    .width(Fill);
                    if !preview.is_empty() {
                        text_col =
                            text_col.push(text(preview).size(13).color(theme::SECONDARY));
                    }
                    entries = entries
                        .push(
                            button(
                                row![sliver, text_col]
                                    .spacing(14)
                                    .align_y(Center)
                                    .width(Fill),
                            )
                            .width(Fill)
                            .padding(Padding::from([14, 10]))
                            .style(theme::btn_row)
                            .on_press(Prefill(h.source_text.clone())),
                        )
                        .push(h_divider());
                }
            }
            entries = entries.push(container(text("")).height(90));

            let body = container(
                column![
                    title_block,
                    search_bar,
                    scrollable(entries)
                        .width(Fill)
                        .height(Fill)
                        .direction(theme::slim_scrollbar_dir())
                        .style(theme::scrollable),
                ]
                .spacing(16)
                .width(Fill)
                .height(Fill),
            )
            .width(Fill)
            .height(Fill)
            .padding(Padding {
                top: 8.0,
                right: 28.0,
                bottom: 0.0,
                left: 28.0,
            });
            let content = column![titlebar, body].width(Fill).height(Fill);

            let pill = container(
                button(
                    row![
                        container(icon(Icon::Camera, 15.0, theme::PAPER))
                            .width(34)
                            .height(34)
                            .center_x(34)
                            .center_y(34)
                            .style(|_| container::Style {
                                background: Some(Background::Color(theme::INK)),
                                border: Border {
                                    radius: 999.0.into(),
                                    ..Default::default()
                                },
                                ..Default::default()
                            }),
                        text("返回翻译")
                            .size(14.5)
                            .color(theme::INK),
                    ]
                    .spacing(10)
                    .align_y(Center),
                )
                .padding(Padding {
                    top: 5.0,
                    right: 18.0,
                    bottom: 5.0,
                    left: 5.0,
                })
                .style(theme::btn_capsule_circle)
                .on_press(History),
            )
            .width(Fill)
            .height(Fill)
            .padding(Padding {
                top: 0.0,
                right: 0.0,
                bottom: 20.0,
                left: 0.0,
            })
            .align_x(Center)
            .align_y(Alignment::End);

            return theme::wrap_window_frame(stack![content, pill]);
        }

        // ── Main Translator Surface (Ivory Tide + Desktop Dual-Pane) ────────
        // Row 1: Pure integrated titlebar (no business controls mixed with window buttons).
        let on_wayland = cfg!(target_os = "linux") && std::env::var_os("WAYLAND_DISPLAY").is_some();
        let mut titlebar = row![
            mouse_area(
                container(
                    text("Scano")
                        .size(theme::BRAND_COMPACT_SIZE)
                        .font(theme::ui_semibold())
                        .color(theme::INK),
                )
                .padding(Padding::from([0, 6])),
            )
            .on_press(DragWindow)
            .on_double_click(MaximizeWindow)
            .on_right_press(ShowWindowMenu),
            drag_space(),
            tip(bar_btn(Icon::History, 17.5, theme::GLYPH, Some(History)).into(), "历史记录"),
        ]
        .spacing(2)
        .height(46)
        .padding(Padding {
            top: 8.0,
            right: 12.0,
            bottom: 0.0,
            left: 22.0,
        })
        .align_y(Center);
        if !on_wayland {
            let pin_icon = if self.pinned {
                Icon::PinFilled
            } else {
                Icon::Pin
            };
            let pin_color = if self.pinned { theme::INK } else { theme::GLYPH };
            titlebar = titlebar.push(tip(
                bar_btn(pin_icon, 16.5, pin_color, Some(Pin)).into(),
                if self.pinned { "取消置顶" } else { "窗口置顶" },
            ));
        }
        titlebar = titlebar
            .push(tip(
                bar_btn(Icon::Settings, 17.5, theme::GLYPH, Some(OpenSettings)).into(),
                "设置",
            ))
            .push(container(text("")).width(4))
            .push(win_ctrls(true));

        // ── Constant 1 + 1 Dual-Pane Workspace (Language bar + Split aligned to the exact same divider x) ──
        let can_swap = self.primary().is_some() || self.source.is_some() || self.target.is_some();
        let swap_tip = if self.primary().is_some() {
            "互换语言并反向翻译"
        } else {
            "互换源语言与目标语言"
        };
        let swap_color = if can_swap {
            theme::INK
        } else {
            theme::TERTIARY
        };
        let speaking = self.speaking_key.clone();
        let split_ratio = self.split_ratio;
        let menu_sources = sources.clone();
        let menu_selected_source = selected_source.clone();
        let make_workspace = move |avail: Size| -> Element<'_, Event> {
            let split_w = 9.0_f32;
            let usable = (avail.width - split_w).max(400.0);
            let ratio = split_ratio.unwrap_or(0.5).clamp(0.25, 0.75);
            let left_px = (usable * ratio).clamp(200.0, (usable - 200.0).max(200.0));
            let col_pad = 20.0_f32;

            let compact_trigger = |label: String, text_sz: f32, which: OpenMenu| {
                let open = self.open_menu == Some(which);
                button(
                    row![
                        text(label)
                            .size(text_sz)
                            .color(if open { theme::INK } else { theme::SECONDARY }),
                        icon(
                            Icon::ChevronDown,
                            11.5,
                            if open { theme::INK } else { theme::GLYPH },
                        ),
                    ]
                    .spacing(4)
                    .align_y(Center),
                )
                .padding(Padding::from([4, 7]))
                .style(theme::btn_ghost)
                .on_press(ToggleMenu(Some(which)))
            };

            let mut left_lang = row![compact_trigger(
                selected_source_lang.to_string(),
                14.0,
                OpenMenu::SourceLang,
            )]
            .spacing(4)
            .align_y(Center);
            if let Some(hint) = &detected_hint {
                left_lang = left_lang.push(text(hint.clone()).size(13).color(theme::TERTIARY));
            }
            let selected_src_label = selected_source
                .as_ref()
                .map(|s| s.label.clone())
                .unwrap_or_else(|| "选择翻译源".into());
            let mut right_source = row![compact_trigger(
                selected_src_label,
                13.0,
                OpenMenu::Provider,
            )]
            .spacing(2)
            .align_y(Center);
            if let Some(tip_text) = &next_source_tip {
                right_source = right_source.push(
                    tooltip(
                        button(
                            container(icon(Icon::Swap, 13.5, theme::GLYPH))
                                .width(26)
                                .height(26)
                                .center_x(26)
                                .center_y(26),
                        )
                        .width(26)
                        .height(26)
                        .padding(0)
                        .style(theme::btn_ghost)
                        .on_press(NextSource),
                        container(text(tip_text.clone()).size(11).color(theme::FLOAT_TEXT))
                            .padding(Padding::from([3, 7]))
                            .style(theme::tooltip_box),
                        tooltip::Position::Bottom,
                    )
                    .gap(6),
                );
            }
            let lang_bar = row![
                left_lang,
                tip(
                    bar_btn(Icon::Swap, 15.0, swap_color, can_swap.then_some(Swap)).into(),
                    swap_tip,
                ),
                compact_trigger(selected_target.to_string(), 14.0, OpenMenu::TargetLang),
                container(text("")).width(Fill),
                right_source,
            ]
            .spacing(4)
            .height(42)
            .align_y(Center);

            let small_btn = |kind: Icon, color: Color, label: &'static str, ev: Event| {
                tip(
                    button(
                        container(icon(kind, 13.5, color))
                            .width(26)
                            .height(26)
                            .center_x(26)
                            .center_y(26),
                    )
                    .width(26)
                    .height(26)
                    .padding(0)
                    .style(theme::btn_ghost)
                    .on_press(ev)
                    .into(),
                    label,
                )
            };

            let speak_btn = |key: &str, value: String, lang: String, url: Option<String>, tip_idle: &'static str| {
                let active = speaking.as_deref() == Some(key);
                small_btn(
                    if active { Icon::Stop } else { Icon::Volume },
                    if active { theme::INK } else { theme::GLYPH },
                    if active { "停止朗读" } else { tip_idle },
                    Speak(key.to_owned(), value, lang, url),
                )
            };

            // Leftmost column: full-height clickable editor (always child 0 so typing never loses focus)
            // + fixed bottom toolbar for speak / clear / char count.
            let editor_area = mouse_area(
                text_editor(&self.editor)
                    .id("popup-input")
                    .size(body_sz)
                    .line_height(1.48)
                    .height(Fill)
                    .padding(Padding {
                        top: 14.0,
                        right: 4.0,
                        bottom: 12.0,
                        left: 0.0,
                    })
                    .placeholder("写下或粘贴你想翻译的句子…")
                    .style(editor_style)
                    .on_action(Edit),
            )
            .on_press(FocusInput)
            .interaction(iced::mouse::Interaction::Text);

            let mut left_footer = row![].spacing(4).align_y(Center);
            if has_input {
                left_footer = left_footer
                    .push(speak_btn(
                        "src",
                        input.clone(),
                        speak_src_lang.clone(),
                        None,
                        "朗读原文",
                    ))
                    .push(small_btn(Icon::Trash, theme::GLYPH, "清空", ClearInput));
            }
            if char_count > 0 {
                left_footer = left_footer.push(
                    container(text(format!("{char_count} 字")).size(12).color(theme::TERTIARY))
                        .padding(Padding {
                            top: 0.0,
                            right: 0.0,
                            bottom: 0.0,
                            left: 4.0,
                        }),
                );
            }
            let left_footer_bar = container(left_footer)
                .width(Fill)
                .height(48)
                .padding(Padding {
                    top: 0.0,
                    right: 0.0,
                    bottom: 14.0,
                    left: 0.0,
                })
                .align_y(Center);

            let left_col = container(
                column![editor_area, left_footer_bar]
                    .width(Fill)
                    .height(Fill),
            )
            .width(Length::Fixed(left_px))
            .height(Fill)
            .padding(Padding {
                top: 4.0,
                right: col_pad - 4.0,
                bottom: 0.0,
                left: 0.0,
            });

            // Right column: unified translation + dictionary pane (no redundant header or empty hint)
            let card = self.cards.first();
            let ready_text = card.and_then(|c| match &c.status {
                Status::Ready(r) => Some(r.translations.join("\n")),
                _ => None,
            });

            let mut right_body = column![].spacing(14).padding(Padding {
                top: 14.0,
                right: 0.0,
                bottom: 24.0,
                left: 0.0,
            });

            if has_input || self.dict.is_some() || card.is_some() {
                if let Some(c) = card {
                    match &c.status {
                        Status::Loading => {
                            right_body = right_body.push(
                                text("正在翻译…")
                                    .size(14)
                                    .color(theme::TERTIARY),
                            );
                        }
                        Status::Error(e) => {
                            let mut err_actions = row![
                                button(
                                    row![
                                        icon(Icon::Refresh, 13.0, theme::INK),
                                        text("重试").size(12.5).color(theme::INK),
                                    ]
                                    .spacing(5)
                                    .align_y(Center),
                                )
                                .padding(Padding::from([5, 10]))
                                .style(theme::btn_ghost)
                                .on_press(RetryCurrent),
                            ]
                            .spacing(6)
                            .align_y(Center);
                            if sources.len() > 1 {
                                err_actions = err_actions.push(
                                    button(
                                        row![
                                            icon(Icon::Swap, 13.0, theme::SECONDARY),
                                            text("换个翻译源").size(12.5).color(theme::SECONDARY),
                                        ]
                                        .spacing(5)
                                        .align_y(Center),
                                    )
                                    .padding(Padding::from([5, 10]))
                                    .style(theme::btn_ghost)
                                    .on_press(NextSource),
                                );
                            }
                            right_body = right_body.push(
                                column![
                                    text(e.clone())
                                        .size(sub_sz)
                                        .color(theme::INK),
                                    err_actions,
                                ]
                                .spacing(8),
                            );
                        }
                        Status::Ready(_) => {
                            right_body = right_body.push(
                                text(ready_text.clone().unwrap_or_default())
                                    .size(body_sz)
                                    .line_height(1.52)
                                    .color(theme::TRANSLATION_TEXT),
                            );
                        }
                    }
                }

                if let Some(status) = &self.dict {
                    if card.is_some() {
                        right_body = right_body.push(
                            container(h_divider()).padding(Padding {
                                top: 4.0,
                                right: 0.0,
                                bottom: 2.0,
                                left: 0.0,
                            }),
                        );
                    }
                    let dict_src_tag = match status {
                        Status::Ready(d) if !d.source.is_empty() => d.source.clone(),
                        _ => dict_source_label(self.dict_source).to_string(),
                    };
                    let dict_bar = row![
                        text("词典")
                            .size(13)
                            .color(theme::SECONDARY),
                        container(text("")).width(Fill),
                        tip(
                            button(
                                row![
                                    text(dict_src_tag).size(11.5).color(theme::SECONDARY),
                                    icon(Icon::Swap, 11.5, theme::GLYPH),
                                ]
                                .spacing(4)
                                .align_y(Center),
                            )
                            .padding(Padding::from([2, 6]))
                            .style(theme::btn_ghost)
                            .on_press(CycleDictSource)
                            .into(),
                            "切换词典源（自动 / 剑桥 / 有道 / ECDICT 离线）",
                        ),
                    ]
                    .align_y(Center);
                    right_body = right_body.push(dict_bar);
                    match status {
                        Status::Loading => {
                            right_body = right_body.push(
                                text("正在查阅词典…").size(14).color(theme::TERTIARY),
                            );
                        }
                        Status::Error(e) => {
                            right_body = right_body.push(
                                text(e.clone())
                                    .size(14.0)
                                    .color(theme::INK),
                            );
                        }
                        Status::Ready(d) => {
                            let mut head_row = row![
                                text(d.word.clone())
                                    .size((body_sz + 3.0).min(26.0))
                                    .font(theme::ui_semibold())
                                    .color(theme::INK),
                            ]
                            .spacing(8)
                            .align_y(Center);
                            if !d.tags.is_empty() {
                                head_row = head_row.push(
                                    text(d.tags.join(" · "))
                                        .size(11.5)
                                        .color(theme::TERTIARY),
                                );
                            }
                            right_body = right_body.push(head_row.wrap());
                            let mut phones = row![].spacing(8).align_y(Center);
                            for (label, phone, url) in [
                                ("英", &d.uk_phone, &d.uk_speech_url),
                                ("美", &d.us_phone, &d.us_speech_url),
                            ] {
                                let phonetic = phone.as_deref().unwrap_or("");
                                let caption = if phonetic.is_empty() {
                                    format!("{label} 朗读")
                                } else {
                                    format!("{label} /{phonetic}/")
                                };
                                let dkey = format!("dict:{label}");
                                let dactive = speaking.as_deref() == Some(dkey.as_str());
                                phones = phones.push(
                                    button(
                                        row![
                                            icon(
                                                if dactive { Icon::Stop } else { Icon::Volume },
                                                12.5,
                                                if dactive { theme::INK } else { theme::GLYPH },
                                            ),
                                            text(caption).size(12.5).color(theme::SECONDARY),
                                        ]
                                        .spacing(4)
                                        .align_y(Center),
                                    )
                                    .padding(Padding::from([3, 6]))
                                    .style(theme::btn_ghost)
                                    .on_press(Speak(dkey, d.word.clone(), "en".into(), url.clone())),
                                );
                            }
                            right_body = right_body.push(phones.wrap());
                            if !d.forms.is_empty() {
                                let forms_line = d
                                    .forms
                                    .iter()
                                    .map(|(k, v)| format!("{k}: {v}"))
                                    .collect::<Vec<_>>()
                                    .join("  ·  ");
                                right_body = right_body.push(
                                    text(forms_line).size(12.0).color(theme::SECONDARY),
                                );
                            }
                            for (pos, meaning) in &d.definitions {
                                let line = if pos.is_empty() {
                                    row![text(meaning.clone())
                                        .size(sub_sz)
                                        .color(theme::TRANSLATION_TEXT)]
                                } else {
                                    row![
                                        text(pos.clone()).size(12.5).color(theme::SECONDARY),
                                        text(meaning.clone())
                                            .size(sub_sz)
                                            .color(theme::TRANSLATION_TEXT),
                                    ]
                                    .spacing(6)
                                    .align_y(Alignment::End)
                                };
                                right_body = right_body.push(line);
                            }
                            for (a, b) in &d.examples {
                                right_body = right_body.push(
                                    column![
                                        text(a.clone())
                                            .size(sub_sz)
                                            .line_height(1.45)
                                            .color(theme::TRANSLATION_TEXT),
                                        text(b.clone())
                                            .size((sub_sz - 1.5).max(13.0))
                                            .line_height(1.45)
                                            .color(theme::SECONDARY),
                                    ]
                                    .spacing(3),
                                );
                            }
                        }
                    }
                }
            }

            // Draggable main split handle (source <-> translation; double-click resets 50/50).
            let main_split = mouse_area(
                container(v_divider())
                    .width(Length::Fixed(split_w))
                    .height(Fill)
                    .center_x(Length::Fixed(split_w)),
            )
            .on_press(SplitStart)
            .on_double_click(SplitReset)
            .interaction(iced::mouse::Interaction::ResizingHorizontally);

            let mut right_footer = row![container(text("")).width(Fill)]
                .spacing(4)
                .align_y(Center);
            if let Some(value) = &ready_text {
                right_footer = right_footer.push(speak_btn(
                    "card:0",
                    value.clone(),
                    target.clone(),
                    None,
                    "朗读译文",
                ));
            }
            let right_footer_bar = container(right_footer)
                .width(Fill)
                .height(48)
                .padding(Padding {
                    top: 0.0,
                    right: 0.0,
                    bottom: 14.0,
                    left: 0.0,
                })
                .align_y(Center);

            let right_area = container(
                column![
                    scrollable(right_body.width(Fill))
                        .width(Fill)
                        .height(Fill)
                        .direction(theme::slim_scrollbar_dir())
                        .style(theme::scrollable),
                    right_footer_bar,
                ]
                .width(Fill)
                .height(Fill),
            )
            .width(Fill)
            .height(Fill)
            .padding(Padding {
                top: 4.0,
                right: 0.0,
                bottom: 0.0,
                left: col_pad - 4.0,
            });

            column![
                lang_bar,
                h_divider(),
                row![left_col, main_split, right_area]
                    .width(Fill)
                    .height(Fill),
            ]
            .width(Fill)
            .height(Fill)
            .into()
        };

        let body = container(responsive(make_workspace))
            .width(Fill)
            .height(Fill)
            .padding(Padding {
                top: 2.0,
                right: 28.0,
                bottom: 0.0,
                left: 28.0,
            });

        let content = column![titlebar, body].width(Fill).height(Fill);

        // ── Floating Bottom Capsule (ONE solid ink circle in the middle) ────
        let caption: Option<String> = if let Some((_, msg)) = &self.feedback {
            Some(msg.clone())
        } else if trans_error {
            Some("翻译失败，请重试".to_string())
        } else if trans_loading {
            Some("正在翻译".to_string())
        } else if dict_loading {
            Some("正在查词".to_string())
        } else {
            None
        };

        let left_circle = tip_top(
            button(
                container(icon(Icon::ScanText, 19.0, theme::INK))
                    .width(Fill)
                    .height(Fill)
                    .center_x(Fill)
                    .center_y(Fill),
            )
            .width(48)
            .height(48)
            .padding(0)
            .style(theme::btn_capsule_circle)
            .on_press(CaptureOcr)
            .into(),
            "截图识字",
        );

        let center_circle = tip_top(
            button(
                container(icon(Icon::Camera, 20.0, theme::PAPER))
                    .width(Fill)
                    .height(Fill)
                    .center_x(Fill)
                    .center_y(Fill),
            )
            .width(56)
            .height(56)
            .padding(0)
            .style(theme::btn_ink_circle)
            .on_press(CaptureTranslate)
            .into(),
            "截图翻译",
        );

        let right_circle = tip_top(
            button(
                container(icon(
                    Icon::Copy,
                    18.5,
                    if primary_text.is_some() {
                        theme::INK
                    } else {
                        theme::TERTIARY
                    },
                ))
                .width(Fill)
                .height(Fill)
                .center_x(Fill)
                .center_y(Fill),
            )
            .width(48)
            .height(48)
            .padding(0)
            .style(theme::btn_capsule_circle)
            .on_press_maybe(primary_text.map(Copy))
            .into(),
            "复制译文",
        );

        let capsule = container(
            row![left_circle, center_circle, right_circle]
                .spacing(16)
                .align_y(Center),
        )
        .padding(5)
        .style(theme::capsule_shell);

        let mut dock_col = column![].spacing(12).align_x(Center);
        if let Some(msg) = caption {
            dock_col = dock_col.push(text(msg).size(13.5).color(theme::SECONDARY));
        }
        dock_col = dock_col.push(capsule);

        let bottom_dock = container(dock_col)
        .width(Fill)
        .height(Fill)
        .padding(Padding {
            top: 0.0,
            right: 0.0,
            bottom: 18.0,
            left: 0.0,
        })
        .align_x(Center)
        .align_y(Alignment::End);

        let mut layers = stack![content, bottom_dock];
        if let Some(which) = self.open_menu {
            let mut list_col = column![].spacing(2).width(Fill);
            let (align_x, left_pad, right_pad, menu_w) = match which {
                OpenMenu::SourceLang => {
                    for lang in SOURCE_LANGS {
                        let active = lang == selected_source_lang;
                        list_col = list_col.push(
                            button(
                                text(lang.to_string())
                                    .size(13.5)
                                    .color(if active { theme::INK } else { theme::REPLY }),
                            )
                            .width(Fill)
                            .padding(Padding::from([6, 10]))
                            .style(theme::btn_nav(active))
                            .on_press(SelectSourceLang(lang)),
                        );
                    }
                    (Alignment::Start, 28.0, 0.0, 152.0)
                }
                OpenMenu::TargetLang => {
                    for lang in TARGET_LANGS {
                        let active = lang == selected_target;
                        list_col = list_col.push(
                            button(
                                text(lang.to_string())
                                    .size(13.5)
                                    .color(if active { theme::INK } else { theme::REPLY }),
                            )
                            .width(Fill)
                            .padding(Padding::from([6, 10]))
                            .style(theme::btn_nav(active))
                            .on_press(SelectTarget(lang)),
                        );
                    }
                    (Alignment::Start, 148.0, 0.0, 152.0)
                }
                OpenMenu::Provider => {
                    for src in menu_sources {
                        let active = menu_selected_source
                            .as_ref()
                            .is_some_and(|s| s.id == src.id);
                        list_col = list_col.push(
                            button(
                                text(src.label.clone())
                                    .size(13.0)
                                    .color(if active { theme::INK } else { theme::REPLY }),
                            )
                            .width(Fill)
                            .padding(Padding::from([6, 10]))
                            .style(theme::btn_nav(active))
                            .on_press(SelectSource(src)),
                        );
                    }
                    (Alignment::End, 0.0, 28.0, 176.0)
                }
            };
            let menu_card = container(
                scrollable(list_col)
                    .width(Fill)
                    .direction(theme::slim_scrollbar_dir())
                    .style(theme::scrollable),
            )
            .width(Length::Fixed(menu_w))
            .max_height(280.0)
            .padding(5)
            .style(|_| container::Style {
                text_color: Some(theme::INK),
                background: Some(Background::Color(theme::PAPER)),
                border: Border {
                    color: theme::BORDER_STRONG,
                    width: 1.0,
                    radius: 10.0.into(),
                },
                shadow: theme::SHADOW_CAPSULE,
                snap: true,
            });
            let backdrop = mouse_area(container(text("")).width(Fill).height(Fill))
                .on_press(ToggleMenu(None));
            let positioned = container(menu_card)
                .width(Fill)
                .height(Fill)
                .padding(Padding {
                    top: 90.0,
                    right: right_pad,
                    bottom: 16.0,
                    left: left_pad,
                })
                .align_x(align_x)
                .align_y(Alignment::Start);
            layers = layers.push(backdrop).push(positioned);
        }

        theme::wrap_window_frame(layers)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn ready() -> Arc<TranslateResponse> {
        Arc::new(TranslateResponse {
            translations: vec!["你好".into()],
            detected_source_lang: Some("en".into()),
            ..Default::default()
        })
    }

    #[test]
    fn edit_invalidates_timer_and_both_responses() {
        let mut p = PopupState::default();
        let cfg = AppConfig::default();
        let _ = p.update(Event::Prefill("hello".into()),&cfg,&mut None);
        let old = p.translation_seq;
        let _ = p.update(Event::Edit(text_editor::Action::Edit(text_editor::Edit::Insert('x'))),&cfg,&mut None);
        let _ = p.update(Event::Start(old),&cfg,&mut None);
        assert!(p.cards.is_empty());
        let _ = p.update(Event::Start(p.translation_seq),&cfg,&mut None);
        let _ = p.update(Event::Translation(old,0,Ok(ready())),&cfg,&mut None);
        let _ = p.update(Event::Dictionary(old,Err("stale".into())),&cfg,&mut None);
        assert!(matches!(p.cards[0].status,Status::Loading));
        assert!(matches!(p.dict,Some(Status::Loading)));
        assert!(p.history.entries.is_empty());
    }

    #[test]
    fn swap_reverses_and_restarts() {
        let mut p = PopupState::default();
        let cfg = AppConfig::default();
        let _ = p.update(Event::Prefill("hello".into()),&cfg,&mut None);
        p.cards[0].status = Status::Ready(ready());
        let _ = p.update(Event::Swap,&cfg,&mut None);
        assert_eq!(p.editor.text(),"你好");
        assert_eq!(p.target.as_deref(),Some("en"));
        assert!(matches!(p.dict, Some(Status::Loading)));
        assert_eq!(p.cards.len(),1);
        assert!(matches!(p.cards[0].status,Status::Loading));
    }
    #[test]
    fn switching_source_preserves_in_flight_dictionary() {
        let mut p = PopupState::default();
        let cfg = AppConfig::default();
        let _ = p.update(Event::Prefill("beautiful".into()), &cfg, &mut None);
        let d_seq = p.dictionary_seq;
        assert!(matches!(p.dict, Some(Status::Loading)));
        let _ = p.update(Event::NextSource, &cfg, &mut None);
        let _ = p.update(Event::NextSource, &cfg, &mut None);
        assert_eq!(p.dictionary_seq, d_seq);
        let entry = Arc::new(DictEntry {
            source: "剑桥词典".into(),
            word: "beautiful".into(),
            uk_phone: Some("ˈbjuːtɪfl".into()),
            us_phone: None,
            uk_speech_url: None,
            us_speech_url: None,
            definitions: vec![("adj.".into(), "美丽的".into())],
            examples: vec![],
            tags: vec![],
            forms: vec![],
        });
        let _ = p.update(Event::Dictionary(d_seq, Ok(entry)), &cfg, &mut None);
        assert!(matches!(p.dict, Some(Status::Ready(_))));
    }

    #[test]
    fn switching_source_during_debounce_still_starts_dictionary() {
        let mut p = PopupState::default();
        let cfg = AppConfig::default();
        for ch in "apple".chars() {
            let _ = p.update(
                Event::Edit(text_editor::Action::Edit(text_editor::Edit::Insert(ch))),
                &cfg,
                &mut None,
            );
        }
        assert!(p.dict.is_none());
        let _ = p.update(Event::NextSource, &cfg, &mut None);
        assert!(matches!(p.dict, Some(Status::Loading)));
    }

    #[test]
    fn overlay_handoff_replaces_window_and_dispatches_all_paragraphs() {
        use crate::{Action, App, Msg, Pane, Sheet, WindowKind, pipeline::Document};
        use scano_core::{model::*, layout::cluster_lines_to_paragraphs};
        let img = Arc::new(image::RgbaImage::new(100,50));
        let id = window::Id::unique();
        let mut pane = Pane::new(id,img.clone(),false,0);
        let paragraphs = ["first","second"].into_iter().flat_map(|word| {
            cluster_lines_to_paragraphs(vec![OcrLine {
                bbox: RectF { x: 0., y: 0., w: 50., h: 12. },
                text: word.into(), confidence: 1.,
            }],&img)
        }).collect();
        let session = TranslationOverlaySession {
            original_image: img.clone(), inpainted_image: img.clone(), rendered_image: img,
            image_width: 100, image_height: 50, dpi_scale: 1., paragraphs,
            selection: None, hovered_para_id: None, view_mode: OverlayViewMode::Translated,
        };
        pane.sheet = Some(Sheet::new(Box::new(Document::new(session,vec![None,None]))));
        let mut app = App {
            windows: [(id, WindowKind::Pane(pane))].into(),
            geometry: Geometry::default(), popup_focused: false, settings_size: None, ocr_size: None, clipboard: None, capturing: false, capturing_since: None,
            cfg: Arc::new(AppConfig { popup_enabled_ids: vec![], ..Default::default() }),
            #[cfg(windows)]
            _tray: None,
            #[cfg(windows)]
            hotkeys: None,
            #[cfg(windows)]
            win_overlay: None,
        };
        let _ = app.update(Msg::Do(id,Action::ToPopup));
        assert!(!app.windows.contains_key(&id));
        assert_eq!(app.windows.len(),1);
        let (&popup_id,WindowKind::Popup(p)) = app.windows.iter().next().unwrap() else { panic!() };
        assert!(p.pinned);
        assert_eq!(p.editor.text(),"first\nsecond");
        assert_eq!(p.cards.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),["volcengine"]);
        assert!(p.cards.iter().all(|c| matches!(c.status,Status::Loading)));
        let _ = app.update(Msg::Popup(popup_id,Event::Blur));
        assert!(app.windows.contains_key(&popup_id));
        let _ = app.update(Msg::Popup(popup_id,Event::Pin));
        let _ = app.update(Msg::Popup(popup_id,Event::Blur));
        assert!(app.windows.contains_key(&popup_id));
        let _ = app.update(Msg::Popup(popup_id,Event::Close));
        assert!(app.windows.is_empty());
    }
}
