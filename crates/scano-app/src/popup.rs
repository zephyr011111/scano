use crate::{
    icons::{Icon, bar_btn, icon, window_controls},
    theme::{self, Tide},
};
use iced::{
    Alignment, Background, Border, Center, Color, Element, Fill, Length, Padding, Point, Size,
    Task,
    widget::{
        button, column, container, mouse_area, pick_list, responsive, row, scrollable, stack,
        text, text_editor, text_input, tooltip,
    },
    window,
};
use scano_core::{config::AppConfig, history::*, lang::{is_dict_query, smart_target_lang}};
use scano_platform::{clipboard::SystemClipboard, tts};
use scano_translate::{DictEntry, TranslateRequest, TranslateResponse, YoudaoDictClient};
use std::{fmt, sync::Arc, time::{Duration, SystemTime, UNIX_EPOCH}};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetLang {
    Auto,
    Zh,
    En,
    Ja,
}

const TARGET_LANGS: [TargetLang; 4] = [
    TargetLang::Auto,
    TargetLang::Zh,
    TargetLang::En,
    TargetLang::Ja,
];

impl TargetLang {
    fn from_code(code: Option<&str>) -> Self {
        match code {
            Some("zh-CHS" | "zh" | "zh-CN") => Self::Zh,
            Some("en") => Self::En,
            Some("ja") => Self::Ja,
            _ => Self::Auto,
        }
    }

    fn code(self) -> Option<&'static str> {
        match self {
            Self::Auto => None,
            Self::Zh => Some("zh-CHS"),
            Self::En => Some("en"),
            Self::Ja => Some("ja"),
        }
    }
}

impl fmt::Display for TargetLang {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Auto => f.write_str("自动目标"),
            Self::Zh => f.write_str("中文"),
            Self::En => f.write_str("英文"),
            Self::Ja => f.write_str("日文"),
        }
    }
}

fn lang_label(code: &str) -> &str {
    match code {
        "zh-CHS" | "zh" | "zh-CN" => "中文",
        "en" => "英文",
        "ja" => "日文",
        "auto" => "自动检测",
        other => other,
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
            transparent: cfg!(not(windows)),
            level: window::Level::Normal,
            ..Default::default()
        }
    }
}

#[derive(Clone, Debug)]
pub enum Event {
    Blur, Resize(Size), Move(Point), Close, Pin, History, Clear, ClearInput, Search(String),
    CaptureTranslate, CaptureOcr, OpenSettings,
    DragWindow, MinimizeWindow, MaximizeWindow, ShowWindowMenu,
    Edit(text_editor::Action), Prefill(String), SelectTarget(TargetLang), Swap,
    #[allow(dead_code)]
    Fold(usize), Copy(String),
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

#[derive(Default)]
pub struct PopupState {
    pub pinned: bool,
    editor: text_editor::Content,
    request_seq: u64,
    target: Option<String>,
    cards: Vec<Card>,
    dict: Option<Status<DictEntry>>,
    history: HistoryStore,
    cleared_at: Option<u64>,
    show_history: bool,
    search: String,
    speaking_key: Option<String>,
    split_ratio: Option<f32>,
    pub dragging_split: bool,
}

fn source_lang(input: &str) -> &'static str {
    if input.chars().any(|c| ('ぁ'..='ヿ').contains(&c)) { "ja" }
    else if smart_target_lang(input,None) == "en" { "zh-CHS" }
    else { "en" }
}

async fn fetch_audio(url: &str) -> Option<Vec<u8>> {
    const MAX_BYTES: usize = 2 * 1024 * 1024;
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(6))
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
        self.request_seq += 1;
        self.cards.clear();
        self.dict = None;
    }

    fn start(&mut self, cfg: &AppConfig) -> Task<Event> {
        let seq = self.request_seq;
        let input = self.editor.text().trim().to_owned();
        if input.is_empty() { return Task::none() }
        let request = TranslateRequest {
            from: "auto".into(),
            to: smart_target_lang(&input,self.target.as_deref()),
            texts: vec![input.clone()],
        };
        let mut tasks = vec![];
        if is_dict_query(&input) {
            self.dict = Some(Status::Loading);
            tasks.push(Task::perform(async move {
                YoudaoDictClient::new()?.lookup(&input).await
            }, move |r| Event::Dictionary(seq,r.map(Arc::new).map_err(|e| e.to_string()))));
        }
        let defaults = AppConfig::default();
        let is_text_supported = |cfg: &AppConfig, id: &str| {
            cfg.translate_profiles
                .iter()
                .find(|p| p.id == id)
                .map_or(true, |p| {
                    p.provider != scano_core::config::TranslateProviderKind::YoudaoFree
                })
        };
        let mut active_ids: Vec<String> = cfg
            .popup_enabled_ids
            .iter()
            .filter(|id| is_text_supported(cfg, id))
            .cloned()
            .collect();
        let sources = if active_ids.is_empty() {
            active_ids = defaults.popup_enabled_ids.clone();
            &defaults
        } else {
            cfg
        };
        for (i, id) in active_ids.iter().enumerate() {
            let profile = sources.translate_profiles.iter().find(|p| p.id == *id).cloned();
            self.cards.push(Card { id: id.clone(), folded: false, status: Status::Loading });
            let req = request.clone();
            tasks.push(Task::perform(async move {
                let profile = profile.ok_or("找不到翻译源")?;
                let id = profile.id.clone();
                let engine = tokio::task::spawn_blocking(move || crate::pipeline::engine(&profile))
                    .await.map_err(|e| e.to_string())?.map_err(|e| e.to_string())?;
                let mut response = engine.translate(&req).await.map_err(|e| e.to_string())?;
                if response.translations.join("").trim().is_empty() { return Err("空译文".into()) }
                response.provider_id = id;
                Ok(Arc::new(response))
            },move |r| Event::Translation(seq,i,r)));
        }
        Task::batch(tasks)
    }

    pub fn clear_history(&mut self) {
        self.cleared_at = Some(self.request_seq);
        self.history.clear();
    }

    fn save(&self) {
        if let Err(e) = HistoryStore::default_history_path().and_then(|p| self.history.save(p)) {
            eprintln!("保存历史失败 {e}")
        }
    }

    // Replace the matching head as more sources finish, even if the window closes early.
    fn record(&mut self, limit: usize) {
        if self.cleared_at == Some(self.request_seq) { return }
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
                    let seq = self.request_seq;
                    return Task::perform(async { tokio::time::sleep(Duration::from_millis(350)).await },
                        move |_| Start(seq))
                }
            }
            Start(seq) if seq == self.request_seq => return self.start(cfg),
            Prefill(value) => {
                self.editor = text_editor::Content::with_text(&value);
                self.show_history = false;
                self.invalidate();
                return self.start(cfg)
            }
            Swap => {
                if let Some(r) = self.primary() {
                    let value = r.translations.join("\n");
                    self.target = Some(r.detected_source_lang.clone().filter(|s| !s.is_empty() && s != "auto")
                        .unwrap_or_else(|| source_lang(&self.editor.text()).into()));
                    return self.update(Prefill(value),cfg,clipboard)
                }
            }
            SelectTarget(lang) => {
                self.target = lang.code().map(str::to_owned);
                self.invalidate();
                return self.start(cfg)
            }
            ClearInput => {
                self.editor = text_editor::Content::new();
                self.invalidate();
            }
            Translation(seq,i,result) if seq == self.request_seq => {
                let ok = result.is_ok();
                if let Some(card) = self.cards.get_mut(i) {
                    card.status = result.into();
                    if ok { self.record(cfg.general.history_limit) }
                }
            }
            Dictionary(seq,result) if seq == self.request_seq => {
                let ok = result.is_ok();
                self.dict = Some(result.into());
                if ok { self.record(cfg.general.history_limit) }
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
                    self.split_ratio = Some(ratio.clamp(0.18, 0.65));
                }
            }
            SplitEnd => self.dragging_split = false,
            SplitReset => {
                self.split_ratio = None;
                self.dragging_split = false;
            }
            Copy(value) => if let Some(c) = clipboard {
                if let Err(e) = c.set_text(value) { eprintln!("{e}") }
            },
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

    pub fn view(&self, font_size: u8) -> Element<'_, Event> {
        use Event::*;
        let body_sz = font_size.clamp(14, 26) as f32;
        let sub_sz = (body_sz - 3.0).max(13.5);
        let title_sz = (body_sz + 8.0).min(32.0);
        let input = self.editor.text();
        let trimmed = input.trim();
        let has_input = !trimmed.is_empty();
        let char_count = input.chars().count();
        let target = smart_target_lang(&input, self.target.as_deref());
        let selected_target = TargetLang::from_code(self.target.as_deref());
        let detected = self
            .primary()
            .and_then(|r| r.detected_source_lang.as_deref())
            .filter(|s| !s.is_empty() && *s != "auto")
            .unwrap_or_else(|| source_lang(&input));
        let source_title = if has_input {
            lang_label(detected).to_string()
        } else {
            "自动检测".to_string()
        };
        let is_loading = self.cards.iter().any(|c| matches!(c.status, Status::Loading))
            || matches!(self.dict, Some(Status::Loading));
        let primary_text = self.primary().map(|r| r.translations.join("\n"));
        let has_reply = primary_text.is_some() || matches!(self.dict, Some(Status::Ready(_)));

        let tide = if self.show_history {
            Tide::Idle
        } else if is_loading || has_reply {
            Tide::Speaking
        } else {
            Tide::Listening
        };
        let tide_height = if self.show_history { 115.0 } else { 220.0 };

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
        let tide_bg = container(
            container(text(""))
                .width(Fill)
                .height(tide_height)
                .style(theme::tide_layer(tide)),
        )
        .width(Fill)
        .height(Fill)
        .align_y(Alignment::End);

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
                        .font(theme::serif_semibold())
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
                            .font(theme::serif())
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
                            .size(sub_sz)
                            .font(theme::serif_medium())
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
                            .font(theme::ui_semibold())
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

            return container(stack![tide_bg, content, pill])
                .width(Fill)
                .height(Fill)
                .padding(if cfg!(windows) { 0 } else { 1 })
                .style(theme::window_frame)
                .into();
        }

        // ── Main Translator Surface (Ivory Tide + Desktop Dual-Pane) ────────
        // Row 1: Pure integrated titlebar (no business controls mixed with window buttons).
        let on_wayland = cfg!(target_os = "linux") && std::env::var_os("WAYLAND_DISPLAY").is_some();
        let mut titlebar = row![
            mouse_area(
                container(
                    text("Scano")
                        .size(16)
                        .font(theme::serif_semibold())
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
            let pin_color = if self.pinned { theme::INK } else { theme::GLYPH };
            titlebar = titlebar.push(tip(
                bar_btn(Icon::Pin, 16.5, pin_color, Some(Pin)).into(),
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

        // Row 2: Dedicated language bar, mathematically centered at exact 50% width
        // directly above the vertical hairline divider.
        let swap_color = if self.primary().is_some() {
            theme::INK
        } else {
            theme::TERTIARY
        };
        let lang_bar = row![
            container(text(source_title).size(14).color(theme::SECONDARY))
                .width(Fill)
                .padding(Padding {
                    top: 0.0,
                    right: 14.0,
                    bottom: 0.0,
                    left: 0.0,
                })
                .align_x(Alignment::End),
            tip(
                bar_btn(Icon::Swap, 15.5, swap_color, self.primary().map(|_| Swap)).into(),
                "互换语言",
            ),
            container(
                pick_list(TARGET_LANGS, Some(selected_target), SelectTarget)
                    .text_size(14)
                    .padding(Padding::from([4, 6]))
                    .style(theme::pick_list_plain)
                    .menu_style(theme::menu),
            )
            .width(Fill)
            .padding(Padding {
                top: 0.0,
                right: 0.0,
                bottom: 0.0,
                left: 14.0,
            })
            .align_x(Alignment::Start),
        ]
        .height(42)
        .align_y(Center);

        // ── 1 + N Multi-Column Workspace (1 source left + N uniform engines right) ──
        let n_dict = usize::from(self.dict.is_some());
        let n_right = (n_dict + self.cards.len()).max(1);
        let total_cols = 1 + n_right;

        let speaking = self.speaking_key.clone();
        let split_ratio = self.split_ratio;
        let make_workspace = move |avail: Size| -> Element<'_, Event> {
            let default_ratio = 1.0 / (total_cols as f32);
            let ratio = split_ratio.unwrap_or(default_ratio).clamp(0.18, 0.65);
            let split_w = 9.0_f32;
            let left_px = (avail.width * ratio)
                .max(180.0)
                .min((avail.width - 200.0 - split_w).max(180.0));
            let right_avail = (avail.width - left_px - split_w).max(180.0);
            let fits_right = right_avail / (n_right as f32) >= 196.0;
            let col_pad = if total_cols >= 4 { 14.0 } else { 20.0 };
            let right_col_w = if fits_right {
                Fill
            } else {
                Length::Fixed(216.0)
            };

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

            // Leftmost column: Source input (semibold serif Ink)
            let mut left_hdr = row![
                text("原文")
                    .size(13)
                    .font(theme::ui_semibold())
                    .color(theme::INK),
                container(text("")).width(Fill),
            ]
            .spacing(2)
            .height(32)
            .align_y(Center);
            if char_count > 0 {
                left_hdr = left_hdr.push(
                    container(text(format!("{char_count} 字")).size(12).color(theme::TERTIARY))
                        .padding(Padding {
                            top: 0.0,
                            right: 6.0,
                            bottom: 0.0,
                            left: 0.0,
                        }),
                );
            }
            if has_input {
                left_hdr = left_hdr
                    .push(speak_btn(
                        "src",
                        input.clone(),
                        source_lang(&input).into(),
                        None,
                        "朗读原文",
                    ))
                    .push(small_btn(Icon::Trash, theme::GLYPH, "清空", ClearInput));
            }

            let left_col = container(
                column![
                    left_hdr,
                    h_divider(),
                    scrollable(
                        column![
                            text_editor(&self.editor)
                                .id("popup-input")
                                .font(theme::serif_semibold())
                                .size(body_sz)
                                .line_height(1.48)
                                .padding(Padding {
                                    top: 12.0,
                                    right: 0.0,
                                    bottom: 0.0,
                                    left: 0.0,
                                })
                                .placeholder("写下或粘贴你想翻译的句子…")
                                .style(editor_style)
                                .on_action(Edit),
                            container(text("")).height(110),
                        ]
                        .width(Fill),
                    )
                    .width(Fill)
                    .height(Fill)
                    .direction(theme::slim_scrollbar_dir())
                    .style(theme::scrollable),
                ]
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

            // Build right-side columns (all 100% uniform header + hairline + body)
            let mut right_cols: Vec<Element<'_, Event>> = Vec::with_capacity(n_right);

            if !has_input && self.dict.is_none() && self.cards.is_empty() {
                let empty_hdr = row![
                    text("译文")
                        .size(13)
                        .font(theme::ui_semibold())
                        .color(theme::SECONDARY),
                ]
                .height(32)
                .align_y(Center);
                let empty_body = container(
                    column![
                        text("在左侧开始输入，")
                            .size(body_sz)
                            .font(theme::serif())
                            .color(theme::SECONDARY),
                        text("或轻点下方胶囊，直接截图翻译。")
                            .size(body_sz)
                            .font(theme::serif())
                            .color(theme::TERTIARY),
                    ]
                    .spacing(10),
                )
                .padding(Padding {
                    top: 14.0,
                    right: 0.0,
                    bottom: 0.0,
                    left: 0.0,
                });
                right_cols.push(
                    column![empty_hdr, h_divider(), empty_body]
                        .width(Fill)
                        .height(Fill)
                        .into(),
                );
            } else {
                if let Some(status) = &self.dict {
                    let dict_hdr = row![
                        text("词典")
                            .size(13)
                            .font(theme::ui_semibold())
                            .color(theme::SECONDARY),
                    ]
                    .height(32)
                    .align_y(Center);
                    let mut dict = column![].spacing(8).padding(Padding {
                        top: 12.0,
                        right: 0.0,
                        bottom: 110.0,
                        left: 0.0,
                    });
                    match status {
                        Status::Loading => {
                            dict = dict.push(
                                text("正在查阅词典")
                                    .size(body_sz)
                                    .font(theme::serif())
                                    .color(theme::SECONDARY),
                            );
                        }
                        Status::Error(e) => {
                            dict = dict.push(
                                text(e.clone())
                                    .size(15)
                                    .font(theme::serif())
                                    .color(theme::INK),
                            );
                        }
                        Status::Ready(d) => {
                            dict = dict.push(
                                text(d.word.clone())
                                    .size((body_sz + 4.0).min(28.0))
                                    .font(theme::serif_semibold())
                                    .color(theme::INK),
                            );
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
                            dict = dict.push(phones.wrap());
                            for (pos, meaning) in &d.definitions {
                                let line = if pos.is_empty() {
                                    row![text(meaning.clone())
                                        .size(sub_sz)
                                        .font(theme::serif())
                                        .color(theme::REPLY)]
                                } else {
                                    row![
                                        text(pos.clone()).size(12.5).color(theme::SECONDARY),
                                        text(meaning.clone())
                                            .size(sub_sz)
                                            .font(theme::serif())
                                            .color(theme::REPLY),
                                    ]
                                    .spacing(6)
                                    .align_y(Alignment::End)
                                };
                                dict = dict.push(line);
                            }
                            for (a, b) in &d.examples {
                                dict = dict.push(
                                    column![
                                        text(a.clone())
                                            .size(14.0)
                                            .font(theme::serif())
                                            .color(theme::REPLY),
                                        text(b.clone()).size(12.0).color(theme::SECONDARY),
                                    ]
                                    .spacing(2),
                                );
                            }
                        }
                    }
                    right_cols.push(
                        column![
                            dict_hdr,
                            h_divider(),
                            scrollable(dict)
                                .width(Fill)
                                .height(Fill)
                                .direction(theme::slim_scrollbar_dir())
                                .style(theme::scrollable),
                        ]
                        .width(Fill)
                        .height(Fill)
                        .into(),
                    );
                }

                for (idx, c) in self.cards.iter().enumerate() {
                    let label = match &c.status {
                        Status::Ready(r) => r.provider_name.as_str(),
                        _ => c.id.as_str(),
                    };
                    let ready_text = match &c.status {
                        Status::Ready(r) => Some(r.translations.join("\n")),
                        _ => None,
                    };

                    let mut hdr = row![
                        text(label.to_string())
                            .size(13)
                            .font(theme::ui_semibold())
                            .color(theme::SECONDARY),
                        container(text("")).width(Fill),
                    ]
                    .spacing(2)
                    .height(32)
                    .align_y(Center);

                    if let Some(value) = &ready_text {
                        let ckey = format!("card:{idx}");
                        hdr = hdr
                            .push(speak_btn(
                                &ckey,
                                value.clone(),
                                target.clone(),
                                None,
                                "朗读译文",
                            ))
                            .push(small_btn(
                                Icon::Copy,
                                theme::GLYPH,
                                "复制译文",
                                Copy(value.clone()),
                            ));
                    }

                    let body_text: Element<'_, Event> = match &c.status {
                        Status::Loading => text("正在翻译")
                            .size(body_sz)
                            .font(theme::serif())
                            .color(theme::TERTIARY)
                            .into(),
                        Status::Error(e) => text(e.clone())
                            .size(15)
                            .font(theme::serif())
                            .color(theme::INK)
                            .into(),
                        Status::Ready(_) => text(ready_text.unwrap_or_default())
                            .size(body_sz)
                            .font(theme::serif())
                            .line_height(1.48)
                            .color(theme::REPLY)
                            .into(),
                    };

                    let col_body = container(body_text).width(Fill).padding(Padding {
                        top: 12.0,
                        right: 0.0,
                        bottom: 110.0,
                        left: 0.0,
                    });

                    right_cols.push(
                        column![
                            hdr,
                            h_divider(),
                            scrollable(col_body)
                                .width(Fill)
                                .height(Fill)
                                .direction(theme::slim_scrollbar_dir())
                                .style(theme::scrollable),
                        ]
                        .width(Fill)
                        .height(Fill)
                        .into(),
                    );
                }
            }

            // Draggable main split handle (source <-> translation area ONLY;
            // double-click resets to automatic equal width).
            let main_split = mouse_area(
                container(v_divider())
                    .width(Length::Fixed(split_w))
                    .height(Fill)
                    .center_x(Length::Fixed(split_w)),
            )
            .on_press(SplitStart)
            .on_double_click(SplitReset)
            .interaction(iced::mouse::Interaction::ResizingHorizontally);

            let mut strip = row![].height(Fill);
            let last = right_cols.len().saturating_sub(1);
            for (i, col_el) in right_cols.into_iter().enumerate() {
                if i > 0 {
                    strip = strip.push(v_divider());
                }
                let wrapped = container(col_el).width(right_col_w).height(Fill).padding(
                    Padding {
                        top: 4.0,
                        right: if i == last {
                            if fits_right { 0.0 } else { 8.0 }
                        } else {
                            col_pad
                        },
                        bottom: 0.0,
                        left: if i == 0 { col_pad - 4.0 } else { col_pad },
                    },
                );
                strip = strip.push(wrapped);
            }

            let right_area: Element<'_, Event> = if fits_right {
                container(strip.width(Fill))
                    .width(Fill)
                    .height(Fill)
                    .into()
            } else {
                scrollable(strip)
                    .width(Fill)
                    .height(Fill)
                    .direction(theme::slim_h_scrollbar_dir())
                    .style(theme::scrollable)
                    .into()
            };

            row![left_col, main_split, right_area]
                .width(Fill)
                .height(Fill)
                .into()
        };

        let body = container(
            column![
                lang_bar,
                h_divider(),
                responsive(make_workspace),
            ]
            .width(Fill)
            .height(Fill),
        )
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
        let caption = if is_loading {
            "正在翻译".to_string()
        } else if let Some(r) = self.primary() {
            format!("译自 {}", r.provider_name)
        } else {
            "准备就绪".to_string()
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

        let bottom_dock = container(
            column![
                text(caption).size(13.5).color(theme::SECONDARY),
                capsule,
            ]
            .spacing(12)
            .align_x(Center),
        )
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

        container(stack![tide_bg, content, bottom_dock])
            .width(Fill)
            .height(Fill)
            .padding(if cfg!(windows) { 0 } else { 1 })
            .style(theme::window_frame)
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
        let old = p.request_seq;
        let _ = p.update(Event::Edit(text_editor::Action::Edit(text_editor::Edit::Insert('x'))),&cfg,&mut None);
        let _ = p.update(Event::Start(old),&cfg,&mut None);
        assert!(p.cards.is_empty());
        let _ = p.update(Event::Start(p.request_seq),&cfg,&mut None);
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
        assert!(p.dict.is_none());
        assert_eq!(p.cards.len(),3);
        assert!(matches!(p.cards[0].status,Status::Loading));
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
            geometry: Geometry::default(), clipboard: None, capturing: false,
            cfg: Arc::new(AppConfig { popup_enabled_ids: vec![], ..Default::default() }),
            #[cfg(windows)]
            _tray: None,
            #[cfg(windows)]
            hotkeys: None,
        };
        let _ = app.update(Msg::Do(id,Action::ToPopup));
        assert!(!app.windows.contains_key(&id));
        assert_eq!(app.windows.len(),1);
        let (&popup_id,WindowKind::Popup(p)) = app.windows.iter().next().unwrap() else { panic!() };
        assert!(p.pinned);
        assert_eq!(p.editor.text(),"first\nsecond");
        assert_eq!(p.cards.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),["volcengine","bing","google"]);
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
