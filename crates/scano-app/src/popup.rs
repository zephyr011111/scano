use iced::{Element, Fill, Point, Size, Task, window, widget::{
    button, column, container, row, scrollable, text, text_editor, text_input,
}};
use scano_core::{config::AppConfig, history::*, lang::{is_dict_query, smart_target_lang}};
use scano_platform::{clipboard::SystemClipboard, tts};
use scano_translate::{DictEntry, TranslateRequest, TranslateResponse, YoudaoDictClient};
use std::{sync::Arc, time::{Duration, SystemTime, UNIX_EPOCH}};

#[derive(Default)]
pub struct Geometry {
    pub size: Option<Size>,
    pub position: Option<Point>,
}

impl Geometry {
    pub fn settings(&self) -> window::Settings {
        window::Settings {
            size: self.size.unwrap_or(Size::new(540.,560.)),
            min_size: Some(Size::new(410.,360.)),
            position: self.position.map_or(window::Position::Centered, window::Position::Specific),
            level: window::Level::AlwaysOnTop,
            ..Default::default()
        }
    }
}

#[derive(Clone, Debug)]
pub enum Event {
    Blur, Resize(Size), Move(Point), Close, Pin, History, Clear, Search(String),
    Edit(text_editor::Action), Prefill(String), Cycle, Swap, Fold(usize), Copy(String),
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
            Cycle => {
                self.target = match self.target.as_deref() {
                    None => Some("zh-CHS".into()),
                    Some("zh-CHS") => Some("en".into()),
                    Some("en") => Some("ja".into()),
                    _ => None,
                };
                self.invalidate();
                return self.start(cfg)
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

    pub fn view(&self) -> Element<'_,Event> {
        use Event::*;
        let input = self.editor.text();
        let target = smart_target_lang(&input,self.target.as_deref());
        let name = match target.as_str() {
            "zh-CHS" | "zh" | "zh-CN" => "中文",
            "en" => "英文",
            "ja" => "日文",
            other => other,
        };
        let mode = if self.target.is_none() { "自动" } else { "指定" };
        let bar = row![
            button(text(format!("{mode} → {name}"))).on_press(Cycle),
            button("交换 ⇄").on_press_maybe(self.primary().map(|_| Swap)),
            button("朗读原文").on_press(Speak(input.clone(),source_lang(&input).into(),None)),
            button("历史").on_press(History),
            button(if self.pinned { "取消钉住" } else { "钉住" }).on_press(Pin),
            button("关闭").on_press(Close)
        ].spacing(4).wrap();
        let mut body = column![bar,
            text_editor(&self.editor).id("popup-input").height(110)
                .placeholder("输入或粘贴文本，停顿后自动翻译").on_action(Edit)
        ].spacing(10).padding(12);
        if self.show_history {
            let mut entries = column![].spacing(3);
            for h in self.history.search(&self.search) {
                let label = h.source_text.lines().next().unwrap_or("").chars().take(55).collect::<String>();
                entries = entries.push(button(text(label)).width(Fill).style(button::secondary)
                    .on_press(Prefill(h.source_text.clone())));
            }
            return body.push(row![text_input("搜索原文或译文",&self.search).on_input(Search),
                button("清空历史").on_press(Clear)].spacing(6))
                .push(scrollable(entries).height(Fill)).into()
        }
        let mut results = column![].spacing(10);
        if let Some(status) = &self.dict {
            let mut dict = column![text("有道词典").size(15)].spacing(5);
            match status {
                Status::Loading => dict = dict.push("查词中…"),
                Status::Error(e) => dict = dict.push(text(e)),
                Status::Ready(d) => {
                    let mut phones = row![].spacing(6);
                    for (label,phone,url) in [("英",&d.uk_phone,&d.uk_speech_url),("美",&d.us_phone,&d.us_speech_url)] {
                        phones = phones.push(button(text(format!("{label} /{}/ ▶",phone.as_deref().unwrap_or(""))))
                            .on_press(Speak(d.word.clone(),"en".into(),url.clone())));
                    }
                    dict = dict.push(phones.wrap());
                    for (pos,meaning) in &d.definitions {
                        dict = dict.push(text(format!("{pos} {meaning}")));
                    }
                    for (a,b) in &d.examples {
                        dict = dict.push(text(format!("{a}\n{b}")).size(14));
                    }
                }
            }
            results = results.push(container(dict).width(Fill).padding(10).style(container::rounded_box));
        }
        for (pair_index,pair) in self.cards.chunks(2).enumerate() {
            let mut line = row![].spacing(8);
            for (j,c) in pair.iter().enumerate() {
                let label = match &c.status {
                    Status::Ready(r) => &r.provider_name,
                    _ => &c.id,
                };
                let arrow = if c.folded { "▸" } else { "▾" };
                let mut card = column![button(text(format!("{arrow} {label}")))
                    .style(button::text).on_press(Fold(pair_index*2+j))].spacing(8);
                if !c.folded {
                    card = match &c.status {
                        Status::Loading => card.push("翻译中…"),
                        Status::Error(e) => card.push(text(e)),
                        Status::Ready(r) => {
                            let value = r.translations.join("\n");
                            card.push(text(value.clone())).push(row![
                                button("复制").on_press(Copy(value.clone())),
                                button("朗读").on_press(Speak(value,target.clone(),None))
                            ].spacing(6))
                        }
                    };
                }
                line = line.push(container(card).width(Fill).padding(10).style(container::rounded_box));
            }
            results = results.push(line.width(Fill));
        }
        body = body.push(scrollable(results.width(Fill)).height(Fill));
        body.into()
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
        };
        let _ = app.update(Msg::Do(id,Action::ToPopup));
        assert!(!app.windows.contains_key(&id));
        assert_eq!(app.windows.len(),1);
        let (&popup_id,WindowKind::Popup(p)) = app.windows.iter().next().unwrap() else { panic!() };
        assert_eq!(p.editor.text(),"first\nsecond");
        assert_eq!(p.cards.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),["bing","google"]);
        assert!(p.cards.iter().all(|c| matches!(c.status,Status::Loading)));
        let _ = app.update(Msg::Popup(popup_id,Event::Pin));
        let _ = app.update(Msg::Popup(popup_id,Event::Blur));
        assert!(app.windows.contains_key(&popup_id));
        let _ = app.update(Msg::Popup(popup_id,Event::Pin));
        let _ = app.update(Msg::Popup(popup_id,Event::Blur));
        assert!(app.windows.is_empty());
    }
}
