use crate::{
    icons::{Icon, bar_btn, icon, window_controls},
    theme,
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
    Auto, ZhHans, ZhHant, En, Ja, Ko, Fr, De, Es, Ru, Pt, It, Ar, Th, Vi, Id, Nl, Tr, Hi,
}

const LANG_SPECS: [(TargetLang, Option<&str>, &str); 19] = [
    (TargetLang::Auto, None, "自动选择"),
    (TargetLang::ZhHans, Some("zh-CHS"), "中文（简体）"),
    (TargetLang::ZhHant, Some("zh-CHT"), "中文（繁体）"),
    (TargetLang::En, Some("en"), "英语"),
    (TargetLang::Ja, Some("ja"), "日语"),
    (TargetLang::Ko, Some("ko"), "韩语"),
    (TargetLang::Fr, Some("fr"), "法语"),
    (TargetLang::De, Some("de"), "德语"),
    (TargetLang::Es, Some("es"), "西班牙语"),
    (TargetLang::Ru, Some("ru"), "俄语"),
    (TargetLang::Pt, Some("pt"), "葡萄牙语"),
    (TargetLang::It, Some("it"), "意大利语"),
    (TargetLang::Ar, Some("ar"), "阿拉伯语"),
    (TargetLang::Th, Some("th"), "泰语"),
    (TargetLang::Vi, Some("vi"), "越南语"),
    (TargetLang::Id, Some("id"), "印尼语"),
    (TargetLang::Nl, Some("nl"), "荷兰语"),
    (TargetLang::Tr, Some("tr"), "土耳其语"),
    (TargetLang::Hi, Some("hi"), "印地语"),
];

pub(crate) const SCREENSHOT_TARGETS: [(&str, &str); 10] = [
    ("zh-CHS", "简中"),
    ("zh-CHT", "繁中"),
    ("en", "英语"),
    ("ja", "日语"),
    ("ko", "韩语"),
    ("fr", "法语"),
    ("de", "德语"),
    ("es", "西语"),
    ("ru", "俄语"),
    ("ar", "阿语"),
];

pub(crate) fn target_short_label(code: &str) -> &'static str {
    SCREENSHOT_TARGETS
        .iter()
        .find_map(|&(c, lbl)| (c.eq_ignore_ascii_case(code)).then_some(lbl))
        .unwrap_or("简中")
}

impl TargetLang {
    fn from_code(code: Option<&str>) -> Self {
        let normalized = code
            .map(|s| s.trim().to_ascii_lowercase().replace('_', "-"))
            .unwrap_or_default();
        if normalized.is_empty() || normalized == "auto" {
            return Self::Auto;
        }
        match normalized.as_str() {
            "zh-chs" | "zh-hans" | "zh-cn" | "zh-sg" | "zh" | "chs" | "zhs" | "chi" | "cmn" => {
                Self::ZhHans
            }
            "zh-cht" | "zh-hant" | "zh-tw" | "zh-hk" | "zh-mo" | "cht" | "zht" | "yue" => {
                Self::ZhHant
            }
            "en" | "eng" => Self::En,
            "ja" | "jp" | "jpn" => Self::Ja,
            "ko" | "kor" => Self::Ko,
            "fr" | "fra" | "fre" => Self::Fr,
            "de" | "deu" | "ger" => Self::De,
            "es" | "spa" => Self::Es,
            "ru" | "rus" => Self::Ru,
            "pt" | "por" => Self::Pt,
            "it" | "ita" => Self::It,
            "ar" | "ara" => Self::Ar,
            "th" | "tha" => Self::Th,
            "vi" | "vie" => Self::Vi,
            "id" | "ind" => Self::Id,
            "nl" | "nld" | "dut" => Self::Nl,
            "tr" | "tur" => Self::Tr,
            "hi" | "hin" => Self::Hi,
            other => match other.split('-').next().unwrap_or("") {
                "en" => Self::En,
                "ja" | "jp" => Self::Ja,
                "ko" => Self::Ko,
                "fr" => Self::Fr,
                "de" => Self::De,
                "es" => Self::Es,
                "ru" => Self::Ru,
                "pt" => Self::Pt,
                "it" => Self::It,
                "ar" => Self::Ar,
                "th" => Self::Th,
                "vi" => Self::Vi,
                "id" => Self::Id,
                "nl" => Self::Nl,
                "tr" => Self::Tr,
                "hi" => Self::Hi,
                _ => LANG_SPECS
                    .iter()
                    .find_map(|&(lang, c, _)| {
                        c.is_some_and(|spec| spec.eq_ignore_ascii_case(other))
                            .then_some(lang)
                    })
                    .unwrap_or(Self::Auto),
            },
        }
    }

    fn code(self) -> Option<&'static str> {
        LANG_SPECS.iter().find_map(|&(l, c, _)| (l == self).then_some(c)).flatten()
    }

    fn label(self) -> &'static str {
        LANG_SPECS.iter().find_map(|&(l, _, lbl)| (l == self).then_some(lbl)).unwrap_or("自动选择")
    }
}

impl fmt::Display for TargetLang {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SourceLang(pub TargetLang);

impl fmt::Display for SourceLang {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            TargetLang::Auto => f.write_str("自动检测"),
            other => f.write_str(other.label()),
        }
    }
}

fn lang_label(code: &str) -> &str {
    let trimmed = code.trim();
    if trimmed.is_empty() || trimmed == "auto" {
        return "自动检测";
    }
    match TargetLang::from_code(Some(trimmed)) {
        TargetLang::Auto => trimmed,
        lang => lang.label(),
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
        "microsoft" => "微软",
        "yandex" => "Yandex",
        "deepl" => "DeepL",
        "baidu" => "百度",
        "tencent" => "腾讯",
        "aliyun" => "阿里云",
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
        ("youdao", K::YoudaoFree) => "有道截图".into(),
        ("youdao_web", K::YoudaoWebFree) => "有道网页翻译".into(),
        ("bilibili", K::BilibiliFree) => "哔哩哔哩翻译".into(),
        ("microsoft", K::MicrosoftFree) => "微软翻译".into(),
        ("yandex", K::YandexFree) => "Yandex 翻译".into(),
        (id, _) => id.to_string(),
    }
}

fn format_source_paragraphs(raw: &str) -> String {
    let normalized = raw.replace("\r\n", "\n");
    if !normalized.contains('\n') || normalized.contains("\n\n") {
        return normalized;
    }
    let lines: Vec<&str> = normalized
        .lines()
        .map(str::trim_end)
        .filter(|l| !l.trim().is_empty())
        .collect();
    if lines.len() <= 1 {
        normalized
    } else {
        lines.join("\n\n")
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
    Blur, Move(Point), Close, Pin, History, Clear, DeleteHistory(u64), HoverHistory(Option<u64>), ClearInput, Search(String),
    CaptureTranslate, CaptureOcr, OpenSettings,
    DragWindow, MinimizeWindow, MaximizeWindow, ShowWindowMenu,
    Edit(text_editor::Action), FocusInput, Prefill(String), SelectSourceLang(SourceLang), SelectTarget(TargetLang), Swap,
    SelectSource(SourceOption), NextSource, RetryCurrent, CycleDictSource, ToggleMenu(Option<OpenMenu>),
    Copy(String), ClearFeedback(u64),
    Speak(String, String, String, Option<String>),
    SpeakDone(String),
    SplitStart,
    SplitMove(f32),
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
    hovered_history: Option<u64>,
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
            hovered_history: None,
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
    scano_core::lang::detect_source_lang(input)
}

async fn speak(value: String, lang: String, url: Option<String>) {
    if let Some(url) = url
        && let Some(bytes) = scano_translate::fetch_audio_bytes(&url).await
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

fn normalize_translation_input(raw_input: &str) -> String {
    let normalized = raw_input.replace("\r\n", "\n").replace('\r', "\n");
    let trimmed = normalized.trim_matches('\n');
    if trimmed.trim().is_empty() {
        return String::new();
    }
    trimmed
        .split('\n')
        .map(str::trim_end)
        .collect::<Vec<_>>()
        .join("\n")
}

fn normalized_lang_code(code: Option<&str>) -> Option<String> {
    TargetLang::from_code(code).code().map(str::to_owned)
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
        let raw_input = self.editor.text();
        let input = normalize_translation_input(&raw_input);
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

    pub fn delete_history_entry(&mut self, id: u64) {
        self.history.remove(id);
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
                let action = match action {
                    text_editor::Action::Edit(text_editor::Edit::Paste(s)) => {
                        let formatted = format_source_paragraphs(&s);
                        text_editor::Action::Edit(text_editor::Edit::Paste(Arc::new(formatted)))
                    }
                    other => other,
                };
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
                self.editor = text_editor::Content::with_text(&format_source_paragraphs(&value));
                self.show_history = false;
                self.invalidate();
                return self.start(cfg)
            }
            Swap => {
                if let Some(r) = self.primary() {
                    let value = r.translations.join("\n");
                    let prev_target = normalized_lang_code(self.target.as_deref());
                    let detected = normalized_lang_code(r.detected_source_lang.as_deref());
                    let next_target = normalized_lang_code(self.source.as_deref())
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
            Pin => self.pinned = !self.pinned,
            History => {
                self.show_history = !self.show_history;
                self.hovered_history = None;
            }
            Search(query) => self.search = query,
            Clear => {
                self.hovered_history = None;
                self.clear_history();
                self.save()
            }
            DeleteHistory(id) => {
                if self.hovered_history == Some(id) {
                    self.hovered_history = None;
                }
                if self.history.remove(id) {
                    self.save();
                }
            }
            HoverHistory(id) => {
                self.hovered_history = id;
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
        let v_divider = || container(text("")).width(1).height(Fill).style(theme::divider);
        fn tip_bot<'a>(el: Element<'a, Event>, label: &'static str) -> Element<'a, Event> {
            theme::tip(el, label, tooltip::Position::Bottom, 6.0)
        }
        let drag_space = || theme::drag_strip(DragWindow, MaximizeWindow, ShowWindowMenu);
        let win_ctrls = |with_sep: bool| {
            window_controls(MinimizeWindow, MaximizeWindow, Close, with_sep)
        };

        // ── History View (Miuix browsing surface) ───────────────────────────
        if self.show_history {
            return self.view_history(title_sz, sub_sz);
        }

        // ── Main Translator Surface (Miuix Desktop Dual-Pane Card) ──────────
        // Row 1: Flat integrated titlebar on `#F7F7F7` with compact capture pills.
        let on_wayland = cfg!(target_os = "linux") && std::env::var_os("WAYLAND_DISPLAY").is_some();
        let capture_pill = button(
            row![
                icon(Icon::Camera, 13.5, theme::PRIMARY),
                text("截图翻译").size(12.5).color(theme::PRIMARY),
            ]
            .spacing(5)
            .align_y(Center),
        )
        .padding(Padding::from([5, 11]))
        .style(theme::btn_primary_soft)
        .on_press(CaptureTranslate);

        let ocr_pill = button(
            row![
                icon(Icon::ScanText, 13.5, theme::GLYPH),
                text("识字").size(12.5).color(theme::TEXT_SECONDARY),
            ]
            .spacing(5)
            .align_y(Center),
        )
        .padding(Padding::from([5, 10]))
        .style(theme::btn_ghost)
        .on_press(CaptureOcr);

        let mut titlebar = row![
            mouse_area(
                container(
                    text("Scano")
                        .size(theme::BRAND_COMPACT_SIZE)
                        .font(theme::ui_semibold())
                        .color(theme::INK),
                )
                .padding(Padding {
                    top: 0.0,
                    right: 10.0,
                    bottom: 0.0,
                    left: 4.0,
                }),
            )
            .on_press(DragWindow)
            .on_double_click(MaximizeWindow)
            .on_right_press(ShowWindowMenu),
            capture_pill,
            ocr_pill,
            drag_space(),
            tip_bot(bar_btn(Icon::History, 16.5, theme::GLYPH, Some(History)).into(), "历史记录"),
        ]
        .spacing(4)
        .height(42)
        .padding(Padding {
            top: 6.0,
            right: 10.0,
            bottom: 0.0,
            left: 14.0,
        })
        .align_y(Center);
        if !on_wayland {
            let pin_icon = if self.pinned {
                Icon::PinFilled
            } else {
                Icon::Pin
            };
            let pin_color = if self.pinned {
                theme::PRIMARY
            } else {
                theme::GLYPH
            };
            titlebar = titlebar.push(tip_bot(
                bar_btn(pin_icon, 16.0, pin_color, Some(Pin)).into(),
                if self.pinned { "取消置顶" } else { "窗口置顶" },
            ));
        }
        titlebar = titlebar
            .push(tip_bot(
                bar_btn(Icon::Settings, 16.5, theme::GLYPH, Some(OpenSettings)).into(),
                "设置",
            ))
            .push(container(text("")).width(2))
            .push(win_ctrls(true));

        // ── Constant 1 + 1 Dual-Pane Workspace inside pure-white 16px card ──
        let can_swap = self.primary().is_some() || self.source.is_some() || self.target.is_some();
        let swap_tip = if self.primary().is_some() {
            "互换语言并反向翻译"
        } else {
            "互换源语言与目标语言"
        };
        let swap_color = if can_swap {
            theme::GLYPH
        } else {
            theme::TERTIARY
        };
        let speaking = self.speaking_key.clone();
        let split_ratio = self.split_ratio;
        let menu_sources = sources.clone();
        let menu_selected_source = selected_source.clone();
        let live_status: Option<(String, bool)> = if let Some((_, msg)) = &self.feedback {
            Some((msg.clone(), false))
        } else if trans_error {
            Some(("翻译失败".to_string(), true))
        } else if trans_loading {
            Some(("正在翻译…".to_string(), false))
        } else if dict_loading {
            Some(("正在查词…".to_string(), false))
        } else {
            None
        };
        let copy_text = primary_text.clone();
        let make_workspace = move |avail: Size| -> Element<'_, Event> {
            let split_w = 9.0_f32;
            let col_pad = 20.0_f32;
            let inner_w = (avail.width - col_pad * 2.0).max(400.0);
            let usable = (inner_w - split_w).max(380.0);
            let ratio = split_ratio.unwrap_or(0.5).clamp(0.25, 0.75);
            let left_px = (usable * ratio).clamp(190.0, (usable - 190.0).max(190.0));

            let compact_trigger = |label: String, text_sz: f32, which: OpenMenu| {
                let open = self.open_menu == Some(which);
                button(
                    row![
                        text(label)
                            .size(text_sz)
                            .color(if open { theme::PRIMARY } else { theme::TEXT_PRIMARY }),
                        icon(
                            Icon::ChevronDown,
                            11.5,
                            if open { theme::PRIMARY } else { theme::GLYPH },
                        ),
                    ]
                    .spacing(4)
                    .align_y(Center),
                )
                .padding(Padding::from([5, 9]))
                .style(move |_, status| {
                    if open {
                        button::Style {
                            background: Some(Background::Color(theme::ACCENT_SOFT)),
                            text_color: theme::PRIMARY,
                            border: Border {
                                color: Color::TRANSPARENT,
                                width: 0.0,
                                radius: 8.0.into(),
                            },
                            ..Default::default()
                        }
                    } else {
                        theme::btn_ghost(&theme::app_theme(), status)
                    }
                })
                .on_press(ToggleMenu(Some(which)))
            };

            let mut left_lang = row![compact_trigger(
                selected_source_lang.to_string(),
                13.5,
                OpenMenu::SourceLang,
            )]
            .spacing(4)
            .align_y(Center);
            if let Some(hint) = &detected_hint {
                left_lang = left_lang.push(text(hint.clone()).size(12.5).color(theme::TEXT_MUTED));
            }
            let selected_src_label = selected_source
                .as_ref()
                .map(|s| s.label.clone())
                .unwrap_or_else(|| "选择翻译源".into());
            let right_source = row![compact_trigger(
                selected_src_label,
                12.5,
                OpenMenu::Provider,
            )]
            .spacing(2)
            .align_y(Center);
            let lang_bar = container(
                row![
                    left_lang,
                    theme::tip(
                        bar_btn(Icon::Swap, 14.5, swap_color, can_swap.then_some(Swap)),
                        swap_tip,
                        tooltip::Position::Bottom,
                        6.0,
                    ),
                    compact_trigger(selected_target.to_string(), 13.5, OpenMenu::TargetLang),
                    container(text("")).width(Fill),
                    right_source,
                ]
                .spacing(4)
                .align_y(Center),
            )
            .width(Fill)
            .height(42)
            .padding(Padding::from([0, 12]))
            .align_y(Center);

            let small_btn = |kind: Icon, color: Color, label: &'static str, ev: Event| {
                theme::tip(
                    button(
                        container(icon(kind, 13.5, color))
                            .width(28)
                            .height(28)
                            .center_x(28)
                            .center_y(28),
                    )
                    .width(28)
                    .height(28)
                    .padding(0)
                    .style(theme::btn_icon_ghost)
                    .on_press(ev),
                    label,
                    tooltip::Position::Top,
                    6.0,
                )
            };

            let speak_btn = |key: &str, value: String, lang: String, url: Option<String>, tip_idle: &'static str| {
                let active = speaking.as_deref() == Some(key);
                small_btn(
                    if active { Icon::Stop } else { Icon::Volume },
                    if active { theme::PRIMARY } else { theme::GLYPH },
                    if active { "停止朗读" } else { tip_idle },
                    Speak(key.to_owned(), value, lang, url),
                )
            };

            // Leftmost column: full-height clickable editor (always child 0 so typing never loses focus)
            // + symmetrical 38px footer bar.
            let editor_area = mouse_area(
                text_editor(&self.editor)
                    .id("popup-input")
                    .size(body_sz)
                    .line_height(1.65)
                    .height(Fill)
                    .padding(Padding {
                        top: 16.0,
                        right: 10.0,
                        bottom: 14.0,
                        left: 0.0,
                    })
                    .placeholder("写下或粘贴你想翻译的句子…")
                    .style(theme::editor_style)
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
                    container(text(format!("{char_count} 字")).size(12).color(theme::TEXT_MUTED))
                        .padding(Padding {
                            top: 0.0,
                            right: 0.0,
                            bottom: 0.0,
                            left: 6.0,
                        }),
                );
            }
            let left_footer_bar = container(left_footer)
                .width(Fill)
                .height(38)
                .align_y(Center);

            let left_col = container(
                column![editor_area, h_divider(), left_footer_bar]
                    .width(Fill)
                    .height(Fill),
            )
            .width(Length::Fixed(left_px))
            .height(Fill)
            .padding(Padding {
                top: 0.0,
                right: 14.0,
                bottom: 4.0,
                left: 0.0,
            });

            // Right column: unified translation + dictionary pane
            let card = self.cards.first();
            let ready_text = card.and_then(|c| match &c.status {
                Status::Ready(r) => Some(r.translations.join("\n")),
                _ => None,
            });

            let mut right_body = column![].spacing(8).padding(Padding {
                top: 16.0,
                right: 16.0,
                bottom: 16.0,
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
                                .padding(Padding::from([5, 11]))
                                .style(theme::btn_secondary)
                                .on_press(RetryCurrent),
                            ]
                            .spacing(8)
                            .align_y(Center);
                            if sources.len() > 1 {
                                err_actions = err_actions.push(
                                    button(
                                        row![
                                            icon(Icon::Swap, 13.0, theme::REPLY),
                                            text("换个翻译源").size(12.5).color(theme::REPLY),
                                        ]
                                        .spacing(5)
                                        .align_y(Center),
                                    )
                                    .padding(Padding::from([5, 11]))
                                    .style(theme::btn_ghost)
                                    .on_press(NextSource),
                                );
                            }
                            right_body = right_body.push(
                                column![
                                    text(e.clone())
                                        .size(sub_sz)
                                        .color(theme::DANGER),
                                    err_actions,
                                ]
                                .spacing(10),
                            );
                        }
                        Status::Ready(_) => {
                            let para_gap = (body_sz * 0.72).round().clamp(11.0, 16.0);
                            let mut paras = column![].spacing(para_gap).width(Fill);
                            for line in ready_text
                                .as_deref()
                                .unwrap_or("")
                                .lines()
                                .map(str::trim_end)
                                .filter(|l| !l.trim().is_empty())
                            {
                                paras = paras.push(
                                    text(line.to_owned())
                                        .size(body_sz)
                                        .line_height(1.65)
                                        .color(theme::TRANSLATION_TEXT),
                                );
                            }
                            right_body = right_body.push(paras);
                        }
                    }
                }

                if let Some(status) = &self.dict {
                    if card.is_some() {
                        right_body = right_body.push(
                            container(h_divider()).padding(Padding {
                                top: 6.0,
                                right: 0.0,
                                bottom: 6.0,
                                left: 0.0,
                            }),
                        );
                    }
                    right_body = right_body.push(self.view_dict(status, body_sz, sub_sz, speaking.as_deref()));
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

            let mut right_footer = row![].spacing(6).align_y(Center);
            if let Some((msg, is_err)) = &live_status {
                right_footer = right_footer.push(
                    text(msg.clone())
                        .size(12)
                        .color(if *is_err { theme::DANGER } else { theme::TEXT_MUTED }),
                );
            }
            right_footer = right_footer.push(container(text("")).width(Fill));
            if let Some(value) = &ready_text {
                right_footer = right_footer.push(speak_btn(
                    "card:0",
                    value.clone(),
                    target.clone(),
                    None,
                    "朗读译文",
                ));
            }
            if let Some(txt) = copy_text.clone() {
                right_footer = right_footer.push(
                    button(
                        row![
                            icon(Icon::Copy, 13.0, theme::INK),
                            text("复制").size(12).color(theme::INK),
                        ]
                        .spacing(4)
                        .align_y(Center),
                    )
                    .padding(Padding::from([4, 9]))
                    .style(theme::btn_secondary)
                    .on_press(Copy(txt)),
                );
            }
            let right_footer_bar = container(right_footer)
                .width(Fill)
                .height(38)
                .align_y(Center);

            let right_area = container(
                column![
                    scrollable(right_body.width(Fill))
                        .width(Fill)
                        .height(Fill)
                        .direction(theme::slim_scrollbar_dir())
                        .style(theme::scrollable),
                    h_divider(),
                    right_footer_bar,
                ]
                .width(Fill)
                .height(Fill),
            )
            .width(Fill)
            .height(Fill)
            .padding(Padding {
                top: 0.0,
                right: 0.0,
                bottom: 4.0,
                left: 14.0,
            });

            let panes = container(
                row![left_col, main_split, right_area]
                    .width(Fill)
                    .height(Fill),
            )
            .width(Fill)
            .height(Fill)
            .padding(Padding::from([0.0, col_pad]));

            column![lang_bar, h_divider(), panes]
                .width(Fill)
                .height(Fill)
                .into()
        };

        let workspace = container(responsive(make_workspace))
            .width(Fill)
            .height(Fill)
            .style(theme::workspace_card);

        let body = container(workspace)
            .width(Fill)
            .height(Fill)
            .padding(Padding {
                top: 2.0,
                right: 12.0,
                bottom: 12.0,
                left: 12.0,
            });

        let content = column![titlebar, body].width(Fill).height(Fill);

        let mut layers = stack![content];
        if let Some(which) = self.open_menu {
            let backdrop = mouse_area(container(text("")).width(Fill).height(Fill))
                .on_press(ToggleMenu(None));
            let positioned = self.view_dropdown_menu(
                which,
                selected_source_lang,
                selected_target,
                menu_sources,
                menu_selected_source.as_ref(),
            );
            layers = layers.push(backdrop).push(positioned);
        }

        layers.into()
    }

    fn view_history(&self, title_sz: f32, sub_sz: f32) -> Element<'_, Event> {
        use Event::*;
        let back_btn = button(
            row![
                icon(Icon::ChevronLeft, 15.0, theme::INK),
                text("返回翻译").size(13).color(theme::INK),
            ]
            .spacing(4)
            .align_y(Center),
        )
        .padding(Padding::from([5, 10]))
        .style(theme::btn_ghost)
        .on_press(History);

        let titlebar = row![
            back_btn,
            theme::drag_strip(DragWindow, MaximizeWindow, ShowWindowMenu),
            window_controls(MinimizeWindow, MaximizeWindow, Close, false),
        ]
        .spacing(4)
        .height(42)
        .padding(Padding {
            top: 6.0,
            right: 10.0,
            bottom: 0.0,
            left: 10.0,
        })
        .align_y(Center);

        let matches = self.history.search(&self.search);
        let title_block = row![
            column![
                text("历史记录")
                    .size(title_sz.min(theme::PAGE_TITLE_SIZE))
                    .font(theme::ui_semibold())
                    .color(theme::INK),
                text(format!("{} 条记录", matches.len()))
                    .size(12.5)
                    .color(theme::TEXT_MUTED),
            ]
            .spacing(3)
            .width(Fill),
            button(text("清空全部").size(12.5))
                .padding(Padding::from([6, 12]))
                .style(theme::btn_danger)
                .on_press(Clear),
        ]
        .align_y(Alignment::End);

        let search_bar = text_input("搜索原文或译文…", &self.search)
            .size(13.5)
            .padding(Padding::from([9, 14]))
            .style(theme::input_on_canvas)
            .on_input(Search);

        let list_content: Element<'_, Event> = if matches.is_empty() {
            container(
                container(
                    text("还没有保存的翻译记录。")
                        .size(sub_sz.min(14.5))
                        .color(theme::TEXT_SECONDARY),
                )
                .width(Fill)
                .padding(Padding::from([36, 0]))
                .center_x(Fill),
            )
            .width(Fill)
            .style(theme::card)
            .into()
        } else {
            theme::history_list(
                &matches,
                72,
                86,
                self.hovered_history,
                Some(Prefill),
                DeleteHistory,
                HoverHistory,
            )
        };
        let entries = column![list_content, container(text("")).height(16)].width(Fill);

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
            .spacing(12)
            .width(Fill)
            .height(Fill),
        )
        .width(Fill)
        .height(Fill)
        .padding(Padding {
            top: 4.0,
            right: 20.0,
            bottom: 8.0,
            left: 20.0,
        });

        column![titlebar, body].width(Fill).height(Fill).into()
    }

    fn view_dict<'a>(
        &'a self,
        status: &'a Status<DictEntry>,
        body_sz: f32,
        sub_sz: f32,
        speaking: Option<&str>,
    ) -> Element<'a, Event> {
        use Event::*;
        let dict_src_tag = match status {
            Status::Ready(d) if !d.source.is_empty() => d.source.clone(),
            _ => dict_source_label(self.dict_source).to_string(),
        };
        let dict_bar = row![
            text("词典").size(13).color(theme::SECONDARY),
            container(text("")).width(Fill),
            theme::tip(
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
                .on_press(CycleDictSource),
                "切换词典源（自动 / 剑桥 / 有道 / ECDICT 离线）",
                tooltip::Position::Bottom,
                6.0,
            ),
        ]
        .align_y(Center);

        let mut col = column![dict_bar].spacing(16).width(Fill);
        match status {
            Status::Loading => {
                col = col.push(text("正在查阅词典…").size(14).color(theme::TERTIARY));
            }
            Status::Error(e) => {
                col = col.push(text(e.clone()).size(14.0).color(theme::DANGER));
            }
            Status::Ready(d) => {
                // Block 1: head (word + tags), phonetic chips, optional word forms.
                let mut head_row = row![
                    text(d.word.clone())
                        .size((body_sz + 3.0).min(26.0))
                        .font(theme::ui_semibold())
                        .color(theme::INK),
                ]
                .spacing(6)
                .align_y(Center);
                for tag in &d.tags {
                    head_row = head_row.push(
                        container(text(tag.clone()).size(11.5))
                            .padding(Padding::from([1, 6]))
                            .style(theme::badge_neutral),
                    );
                }
                let mut head = column![head_row.wrap()].spacing(8).width(Fill);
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
                    let dactive = speaking == Some(dkey.as_str());
                    phones = phones.push(
                        button(
                            row![
                                icon(
                                    if dactive { Icon::Stop } else { Icon::Volume },
                                    12.5,
                                    if dactive { theme::PRIMARY } else { theme::GLYPH },
                                ),
                                text(caption).size(12.5).color(theme::TEXT_SECONDARY),
                            ]
                            .spacing(5)
                            .align_y(Center),
                        )
                        .padding(Padding::from([4, 9]))
                        .style(theme::btn_secondary)
                        .on_press(Speak(dkey, d.word.clone(), "en".into(), url.clone())),
                    );
                }
                head = head.push(phones.wrap());
                if !d.forms.is_empty() {
                    let forms_line = d
                        .forms
                        .iter()
                        .map(|(k, v)| format!("{k}: {v}"))
                        .collect::<Vec<_>>()
                        .join("  ·  ");
                    head = head.push(
                        text(forms_line)
                            .size(12.0)
                            .line_height(1.45)
                            .color(theme::TEXT_MUTED),
                    );
                }
                col = col.push(head);

                // Block 2: definitions (top-aligned POS tag + meaning).
                if !d.definitions.is_empty() {
                    let mut defs = column![].spacing(6).width(Fill);
                    for (pos, meaning) in &d.definitions {
                        let meaning_text = text(meaning.clone())
                            .size(sub_sz)
                            .line_height(1.55)
                            .color(theme::TRANSLATION_TEXT)
                            .width(Fill);
                        let line = if pos.is_empty() {
                            row![meaning_text]
                        } else {
                            row![
                                container(text(pos.clone()).size(11.5))
                                    .padding(Padding::from([1, 6]))
                                    .style(theme::badge_accent),
                                meaning_text,
                            ]
                            .spacing(8)
                            .align_y(Alignment::Start)
                        };
                        defs = defs.push(line);
                    }
                    col = col.push(defs);
                }

                // Block 3: bilingual examples.
                if !d.examples.is_empty() {
                    let mut exs = column![text("例句").size(12).color(theme::GROUP_TITLE)]
                        .spacing(10)
                        .width(Fill);
                    for (a, b) in &d.examples {
                        exs = exs.push(
                            column![
                                text(a.clone())
                                    .size(sub_sz)
                                    .line_height(1.55)
                                    .color(theme::TRANSLATION_TEXT),
                                text(b.clone())
                                    .size((sub_sz - 1.5).max(13.0))
                                    .line_height(1.55)
                                    .color(theme::TEXT_SECONDARY),
                            ]
                            .spacing(3),
                        );
                    }
                    col = col.push(exs);
                }
            }
        }
        col.into()
    }

    fn view_dropdown_menu(
        &self,
        which: OpenMenu,
        selected_source_lang: SourceLang,
        selected_target: TargetLang,
        menu_sources: Vec<SourceOption>,
        menu_selected_source: Option<&SourceOption>,
    ) -> Element<'_, Event> {
        use Event::*;
        let mut list_col = column![].spacing(2).width(Fill);
        let menu_item = |label: String, size: f32, active: bool, ev: Event| {
            button(
                text(label)
                    .size(size)
                    .color(if active { theme::PRIMARY } else { theme::INK }),
            )
            .width(Fill)
            .padding(Padding::from([7, 10]))
            .style(theme::btn_nav(active))
            .on_press(ev)
        };
        let (align_x, left_pad, right_pad, menu_w) = match which {
            OpenMenu::SourceLang => {
                for &(t, _, _) in &LANG_SPECS {
                    let lang = SourceLang(t);
                    list_col = list_col.push(menu_item(lang.to_string(), 13.0, lang == selected_source_lang, SelectSourceLang(lang)));
                }
                (Alignment::Start, 24.0, 0.0, 152.0)
            }
            OpenMenu::TargetLang => {
                for &(lang, _, _) in &LANG_SPECS {
                    list_col = list_col.push(menu_item(lang.to_string(), 13.0, lang == selected_target, SelectTarget(lang)));
                }
                (Alignment::Start, 148.0, 0.0, 152.0)
            }
            OpenMenu::Provider => {
                for src in menu_sources {
                    let active = menu_selected_source.is_some_and(|s| s.id == src.id);
                    let label = src.label.clone();
                    list_col = list_col.push(menu_item(label, 13.0, active, SelectSource(src)));
                }
                (Alignment::End, 0.0, 24.0, 176.0)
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
            background: Some(Background::Color(theme::CARD_BG)),
            border: Border {
                color: theme::rgba(0xE5, 0xE7, 0xEB, 1.0),
                width: 1.0,
                radius: 12.0.into(),
            },
            shadow: theme::SHADOW_POPUP,
            snap: true,
        });
        container(menu_card)
            .width(Fill)
            .height(Fill)
            .padding(Padding { top: 86.0, right: right_pad, bottom: 16.0, left: left_pad })
            .align_x(align_x)
            .align_y(Alignment::Start)
            .into()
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
    fn target_lang_normalizes_vendor_and_region_codes() {
        assert_eq!(TargetLang::from_code(Some("JA")), TargetLang::Ja);
        assert_eq!(TargetLang::from_code(Some("jp")), TargetLang::Ja);
        assert_eq!(TargetLang::from_code(Some("ja-JP")), TargetLang::Ja);
        assert_eq!(TargetLang::from_code(Some("kor")), TargetLang::Ko);
        assert_eq!(TargetLang::from_code(Some("ko_KR")), TargetLang::Ko);
        assert_eq!(TargetLang::from_code(Some("fra")), TargetLang::Fr);
        assert_eq!(TargetLang::from_code(Some("fr-CA")), TargetLang::Fr);
        assert_eq!(TargetLang::from_code(Some("spa")), TargetLang::Es);
        assert_eq!(TargetLang::from_code(Some("ara")), TargetLang::Ar);
        assert_eq!(TargetLang::from_code(Some("ar-SA")), TargetLang::Ar);
        assert_eq!(TargetLang::from_code(Some("vie")), TargetLang::Vi);
        assert_eq!(TargetLang::from_code(Some("vi-VN")), TargetLang::Vi);
        assert_eq!(TargetLang::from_code(Some("cht")), TargetLang::ZhHant);
        assert_eq!(TargetLang::from_code(Some("zh-TW")), TargetLang::ZhHant);
        assert_eq!(TargetLang::from_code(Some("zh-Hant")), TargetLang::ZhHant);
        assert_eq!(TargetLang::from_code(Some("zh-HK")), TargetLang::ZhHant);
        assert_eq!(TargetLang::from_code(Some("yue")), TargetLang::ZhHant);
        assert_eq!(TargetLang::from_code(Some("zh_CN")), TargetLang::ZhHans);
        assert_eq!(TargetLang::from_code(Some("de-AT")), TargetLang::De);
        assert_eq!(TargetLang::from_code(Some("ru-RU")), TargetLang::Ru);
        assert_eq!(TargetLang::from_code(Some("pt-BR")), TargetLang::Pt);
        assert_eq!(TargetLang::from_code(Some("en-GB")), TargetLang::En);
        assert_eq!(TargetLang::from_code(Some("auto")), TargetLang::Auto);
    }

    #[test]
    fn swap_normalizes_vendor_detected_code() {
        let mut p = PopupState::default();
        let cfg = AppConfig::default();
        let _ = p.update(Event::Prefill("こんにちは".into()), &cfg, &mut None);
        p.cards[0].status = Status::Ready(Arc::new(TranslateResponse {
            translations: vec!["你好".into()],
            detected_source_lang: Some("JA".into()),
            ..Default::default()
        }));
        let _ = p.update(Event::Swap, &cfg, &mut None);
        assert_eq!(p.target.as_deref(), Some("ja"));
    }

    #[test]
    fn normalize_translation_input_preserves_blank_lines() {
        assert_eq!(
            normalize_translation_input("Title  \r\n\r\nFirst para. \n\nSecond para.\n"),
            "Title\n\nFirst para.\n\nSecond para."
        );
        assert_eq!(normalize_translation_input("   \n\n  "), "");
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
            selection: None, view_mode: OverlayViewMode::Translated,
        };
        pane.sheet = Some(Sheet::new(Box::new(Document::new(session,vec![None,None]))));
        let mut app = App {
            windows: [(id, WindowKind::Pane(pane))].into(),
            geometry: Geometry::default(), popup_focused: false, settings_size: None, ocr_size: None, clipboard: None, capturing: false, capturing_since: None, maximized: Default::default(),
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
        assert_eq!(p.editor.text(),"first\n\nsecond");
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
