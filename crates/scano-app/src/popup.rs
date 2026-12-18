use crate::{
    icons::{Icon, icon},
    theme,
};
use iced::{
    Background, Border, Center, Color, Element, Fill, Font, Padding, Point, Size, Task, font,
    widget::{
        button, column, container, pick_list, row, scrollable, space, text, text_editor,
        text_input, tooltip,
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

fn bold_font() -> Font {
    Font {
        weight: font::Weight::Semibold,
        ..Font::DEFAULT
    }
}

fn editor_style(_: &iced::Theme, _: text_editor::Status) -> text_editor::Style {
    text_editor::Style {
        background: Background::Color(theme::SURFACE),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 0.0.into(),
        },
        placeholder: theme::TEXT_MUTED,
        value: theme::TEXT_PRIMARY,
        selection: Color::from_rgba(theme::ACCENT.r, theme::ACCENT.g, theme::ACCENT.b, 0.22),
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
            size: self.size.unwrap_or(Size::new(880., 540.)),
            min_size: Some(Size::new(620., 380.)),
            position: self.position.map_or(window::Position::Centered, window::Position::Specific),
            level: window::Level::Normal,
            ..Default::default()
        }
    }
}

#[derive(Clone, Debug)]
pub enum Event {
    Blur, Resize(Size), Move(Point), Close, Pin, History, Clear, ClearInput, Search(String),
    CaptureTranslate, CaptureOcr, OpenSettings,
    Edit(text_editor::Action), Prefill(String), SelectTarget(TargetLang), Swap, Fold(usize), Copy(String),
    Speak(String, String, Option<String>),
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
    { return }
    if let Err(e) = tts::speak_text(&value,&lang).await { eprintln!("{e}") }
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
        let defaults;
        let sources = if cfg.popup_enabled_ids.is_empty() {
            defaults = AppConfig::default();
            &defaults
        } else { cfg };
        for (i,id) in sources.popup_enabled_ids.iter().enumerate() {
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
            Speak(value,lang,url) => return Task::future(speak(value,lang,url)).discard(),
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

    pub fn view(&self) -> Element<'_, Event> {
        use Event::*;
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
            format!("{}（已检测）", lang_label(detected))
        } else {
            "自动检测".to_string()
        };

        let h_divider = || container(text("")).width(Fill).height(1).style(theme::divider);
        let v_divider = || container(text("")).width(1).height(Fill).style(theme::divider);
        fn tip<'a>(el: Element<'a, Event>, label: &'static str) -> Element<'a, Event> {
            tooltip(
                el,
                container(text(label).size(11).color(theme::FLOAT_TEXT))
                    .padding(Padding::from([3, 7]))
                    .style(theme::tooltip_box),
                tooltip::Position::Bottom,
            )
            .gap(5)
            .into()
        }
        let ghost_btn = |label: &'static str| {
            button(text(label).size(12))
                .padding(Padding::from([4, 8]))
                .style(theme::btn_ghost)
        };

        // ── Quiet top header (Things 3 / DeepL) ─────────────────────────────
        let capture_btn = button(
            row![
                icon(Icon::Camera, 14.0, theme::ACCENT),
                text("截图翻译").size(13).font(bold_font()).color(theme::ACCENT),
            ]
            .spacing(6)
            .align_y(Center),
        )
        .padding(Padding::from([6, 12]))
        .style(theme::btn_soft_accent)
        .on_press(CaptureTranslate);

        let ocr_btn = button(
            row![
                icon(Icon::ScanText, 14.0, theme::TEXT_SECONDARY),
                text("截图识字").size(13).color(theme::TEXT_PRIMARY),
            ]
            .spacing(6)
            .align_y(Center),
        )
        .padding(Padding::from([6, 11]))
        .style(theme::btn_ghost)
        .on_press(CaptureOcr);

        let pin_btn = tip(
            button(icon(
                Icon::Pin,
                14.5,
                if self.pinned {
                    theme::ACCENT
                } else {
                    theme::TEXT_SECONDARY
                },
            ))
            .padding(Padding::from([6, 8]))
            .style(if self.pinned {
                theme::btn_soft_accent
            } else {
                theme::btn_ghost
            })
            .on_press(Pin)
            .into(),
            if self.pinned { "取消置顶" } else { "窗口置顶" },
        );

        let history_btn = tip(
            button(icon(
                Icon::History,
                14.5,
                if self.show_history {
                    theme::ACCENT
                } else {
                    theme::TEXT_SECONDARY
                },
            ))
            .padding(Padding::from([6, 8]))
            .style(if self.show_history {
                theme::btn_soft_accent
            } else {
                theme::btn_ghost
            })
            .on_press(History)
            .into(),
            "翻译历史",
        );

        let settings_btn = tip(
            button(icon(Icon::Settings, 14.5, theme::TEXT_SECONDARY))
                .padding(Padding::from([6, 8]))
                .style(theme::btn_ghost)
                .on_press(OpenSettings)
                .into(),
            "设置",
        );

        let header = row![
            text("Scano")
                .size(16)
                .font(bold_font())
                .color(theme::TEXT_PRIMARY),
            space::horizontal().width(10),
            capture_btn,
            ocr_btn,
            space::horizontal(),
            pin_btn,
            history_btn,
            settings_btn,
        ]
        .spacing(4)
        .align_y(Center);

        if self.show_history {
            let search_bar = row![
                text_input("搜索历史原文或译文…", &self.search)
                    .size(13)
                    .padding(Padding::from([8, 12]))
                    .style(theme::input)
                    .on_input(Search),
                button(
                    row![
                        icon(Icon::Trash, 13.5, theme::TEXT_SECONDARY),
                        text("清空").size(12).color(theme::TEXT_SECONDARY),
                    ]
                    .spacing(5)
                    .align_y(Center),
                )
                .padding(Padding::from([8, 11]))
                .style(theme::btn_ghost)
                .on_press(Clear),
            ]
            .spacing(8)
            .align_y(Center);

            let matches = self.history.search(&self.search);
            let mut entries = column![].spacing(8).width(Fill);
            if matches.is_empty() {
                entries = entries.push(
                    container(text("暂无匹配的历史记录").size(13).color(theme::TEXT_MUTED))
                        .width(Fill)
                        .padding(Padding::from([36, 12]))
                        .center_x(Fill),
                );
            } else {
                for h in matches {
                    let src_line = h
                        .source_text
                        .lines()
                        .next()
                        .unwrap_or("")
                        .chars()
                        .take(90)
                        .collect::<String>();
                    let preview = h
                        .results
                        .first()
                        .and_then(|r| r.translated_text.lines().next())
                        .map(|s| s.chars().take(100).collect::<String>());
                    let mut item = column![
                        text(src_line).size(14).color(theme::TEXT_PRIMARY),
                    ]
                    .spacing(4);
                    if let Some(trans) = preview
                        && !trans.is_empty()
                    {
                        item = item.push(text(trans).size(13).color(theme::TEXT_MUTED));
                    }
                    let row_card = container(
                        button(item)
                            .width(Fill)
                            .padding(Padding::from([10, 14]))
                            .style(theme::btn_ghost)
                            .on_press(Prefill(h.source_text.clone())),
                    )
                    .width(Fill)
                    .style(theme::card);
                    entries = entries.push(row_card);
                }
            }

            let body = column![header, search_bar, scrollable(entries).height(Fill)]
                .spacing(12)
                .width(Fill)
                .height(Fill);
            return container(body)
                .width(Fill)
                .height(Fill)
                .padding(16)
                .style(theme::canvas)
                .into();
        }

        // ── Dual-pane unified card (DeepL / Youdao layout) ──────────────────
        let lang_bar = row![
            container(
                text(source_title)
                    .size(13)
                    .font(bold_font())
                    .color(theme::TEXT_SECONDARY),
            )
            .width(Fill)
            .padding(Padding::from([0, 4])),
            tip(
                button(icon(
                    Icon::Swap,
                    14.5,
                    if self.primary().is_some() {
                        theme::TEXT_PRIMARY
                    } else {
                        theme::TEXT_MUTED
                    },
                ))
                .padding(Padding::from([5, 8]))
                .style(theme::btn_ghost)
                .on_press_maybe(self.primary().map(|_| Swap))
                .into(),
                "互换语言",
            ),
            container(
                row![
                    pick_list(TARGET_LANGS, Some(selected_target), SelectTarget)
                        .text_size(13)
                        .padding(Padding::from([4, 10]))
                        .style(theme::pick_list),
                    space::horizontal(),
                ]
                .align_y(Center),
            )
            .width(Fill)
            .padding(Padding::from([0, 4])),
        ]
        .spacing(8)
        .padding(Padding::from([10, 14]))
        .align_y(Center);

        let left_footer = row![
            text(if char_count > 0 {
                format!("{char_count} 字")
            } else {
                String::new()
            })
            .size(12)
            .color(theme::TEXT_MUTED),
            space::horizontal(),
            tip(
                button(icon(
                    Icon::Volume,
                    14.5,
                    if has_input {
                        theme::TEXT_SECONDARY
                    } else {
                        theme::TEXT_MUTED
                    },
                ))
                .padding(Padding::from([5, 7]))
                .style(theme::btn_ghost)
                .on_press_maybe(
                    has_input.then(|| Speak(input.clone(), source_lang(&input).into(), None))
                )
                .into(),
                "朗读原文",
            ),
            tip(
                button(icon(
                    Icon::Trash,
                    14.0,
                    if has_input {
                        theme::TEXT_SECONDARY
                    } else {
                        theme::TEXT_MUTED
                    },
                ))
                .padding(Padding::from([5, 7]))
                .style(theme::btn_ghost)
                .on_press_maybe(has_input.then_some(ClearInput))
                .into(),
                "清空",
            ),
        ]
        .spacing(2)
        .align_y(Center);

        let left_pane = container(
            column![
                scrollable(
                    text_editor(&self.editor)
                        .id("popup-input")
                        .size(16)
                        .line_height(1.55)
                        .padding(Padding::from([2, 2]))
                        .placeholder("输入或粘贴文字，停顿后自动翻译…")
                        .style(editor_style)
                        .on_action(Edit),
                )
                .width(Fill)
                .height(Fill),
                left_footer,
            ]
            .spacing(10)
            .width(Fill)
            .height(Fill),
        )
        .width(Fill)
        .height(Fill)
        .padding(Padding::from([14, 16]));

        let mut right_content = column![].spacing(14).width(Fill);
        if !has_input && self.dict.is_none() && self.cards.is_empty() {
            right_content = right_content.push(
                container(
                    column![
                        text("译文将在此显示")
                            .size(15)
                            .color(theme::TEXT_MUTED),
                        text("支持中/英/日自动互译，也可点击上方「截图翻译」")
                            .size(12)
                            .color(theme::TEXT_MUTED),
                    ]
                    .spacing(6)
                    .align_x(Center),
                )
                .width(Fill)
                .padding(Padding::from([64, 12]))
                .center_x(Fill),
            );
        }

        if let Some(status) = &self.dict {
            let mut dict = column![].spacing(8);
            match status {
                Status::Loading => {
                    dict = dict.push(text("查词中…").size(13).color(theme::TEXT_MUTED));
                }
                Status::Error(e) => {
                    dict = dict.push(text(e).size(13).color(theme::DANGER));
                }
                Status::Ready(d) => {
                    dict = dict.push(
                        text(&d.word)
                            .size(22)
                            .font(bold_font())
                            .color(theme::TEXT_PRIMARY),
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
                        phones = phones.push(
                            button(
                                row![
                                    icon(Icon::Volume, 12.5, theme::ACCENT),
                                    text(caption).size(12).color(theme::TEXT_SECONDARY),
                                ]
                                .spacing(5)
                                .align_y(Center),
                            )
                            .padding(Padding::from([4, 9]))
                            .style(theme::btn_soft_accent)
                            .on_press(Speak(d.word.clone(), "en".into(), url.clone())),
                        );
                    }
                    dict = dict.push(phones.wrap());
                    let mut defs = column![].spacing(5);
                    for (pos, meaning) in &d.definitions {
                        let line = if pos.is_empty() {
                            row![text(meaning).size(14).color(theme::TEXT_PRIMARY)]
                        } else {
                            row![
                                text(pos).size(13).font(bold_font()).color(theme::ACCENT),
                                text(meaning).size(14).color(theme::TEXT_PRIMARY),
                            ]
                            .spacing(6)
                        };
                        defs = defs.push(line);
                    }
                    dict = dict.push(defs);
                    if !d.examples.is_empty() {
                        let mut exs = column![].spacing(6).padding(Padding::from([4, 0]));
                        for (a, b) in &d.examples {
                            exs = exs.push(
                                column![
                                    text(a).size(13).color(theme::TEXT_SECONDARY),
                                    text(b).size(12).color(theme::TEXT_MUTED),
                                ]
                                .spacing(2),
                            );
                        }
                        dict = dict.push(exs);
                    }
                }
            }
            right_content = right_content.push(dict);
            if !self.cards.is_empty() {
                right_content = right_content.push(h_divider());
            }
        }

        for (idx, c) in self.cards.iter().enumerate() {
            let label = match &c.status {
                Status::Ready(r) => &r.provider_name,
                _ => &c.id,
            };
            let ready_text = match &c.status {
                Status::Ready(r) => Some(r.translations.join("\n")),
                _ => None,
            };

            let mut row_hdr = row![
                text(label)
                    .size(12)
                    .font(bold_font())
                    .color(if idx == 0 {
                        theme::ACCENT
                    } else {
                        theme::TEXT_MUTED
                    }),
                space::horizontal(),
            ]
            .spacing(2)
            .align_y(Center);

            if let Some(value) = &ready_text {
                if !c.folded {
                    row_hdr = row_hdr.push(tip(
                        button(icon(Icon::Volume, 13.5, theme::TEXT_SECONDARY))
                            .padding(Padding::from([4, 6]))
                            .style(theme::btn_ghost)
                            .on_press(Speak(value.clone(), target.clone(), None))
                            .into(),
                        "朗读译文",
                    ));
                }
                row_hdr = row_hdr.push(tip(
                    button(icon(Icon::Copy, 13.5, theme::TEXT_SECONDARY))
                        .padding(Padding::from([4, 6]))
                        .style(theme::btn_ghost)
                        .on_press(Copy(value.clone()))
                        .into(),
                    "复制译文",
                ));
            }
            if idx > 0 {
                row_hdr = row_hdr.push(
                    ghost_btn(if c.folded { "展开" } else { "收起" }).on_press(Fold(idx)),
                );
            }

            let mut block = column![row_hdr].spacing(8);
            if !c.folded {
                block = match &c.status {
                    Status::Loading => block.push(text("翻译中…").size(14).color(theme::TEXT_MUTED)),
                    Status::Error(e) => block.push(text(e).size(13).color(theme::DANGER)),
                    Status::Ready(_) => block.push(
                        text(ready_text.unwrap_or_default())
                            .size(if idx == 0 { 16 } else { 14 })
                            .line_height(1.6)
                            .color(theme::TEXT_PRIMARY),
                    ),
                };
            }
            if idx > 0 {
                right_content = right_content.push(h_divider());
            }
            right_content = right_content.push(block);
        }

        let right_pane = container(scrollable(right_content).width(Fill).height(Fill))
            .width(Fill)
            .height(Fill)
            .padding(Padding::from([14, 16]))
            .style(|_| container::Style {
                background: Some(Background::Color(theme::SURFACE_MUTED)),
                ..Default::default()
            });

        let workspace = container(
            column![
                lang_bar,
                h_divider(),
                row![left_pane, v_divider(), right_pane]
                    .width(Fill)
                    .height(Fill),
            ]
            .width(Fill)
            .height(Fill),
        )
        .width(Fill)
        .height(Fill)
        .style(theme::card);

        container(
            column![header, workspace]
                .spacing(12)
                .width(Fill)
                .height(Fill),
        )
        .width(Fill)
        .height(Fill)
        .padding(16)
        .style(theme::canvas)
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
        assert_eq!(p.cards.len(),2);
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
        assert_eq!(p.cards.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),["bing","google"]);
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
