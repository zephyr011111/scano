use crate::theme;
use iced::{
    Background, Border, Center, Color, Element, Fill, Padding,
    widget::{button, column, container, row, scrollable, space, text, text_editor},
};

#[derive(Clone, Debug)]
pub enum Event {
    Edit(text_editor::Action),
    Copy,
    Translate,
    Close,
}

pub struct OcrState {
    pub content: text_editor::Content,
    pub status: String,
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

impl OcrState {
    pub fn new(initial: &str, status: String) -> Self {
        Self {
            content: text_editor::Content::with_text(initial),
            status,
        }
    }

    pub fn view(&self) -> Element<'_, Event> {
        let editor_card = container(
            scrollable(
                text_editor(&self.content)
                    .id("ocr-output")
                    .size(14)
                    .padding(Padding::from([4, 4]))
                    .placeholder("未识别到文字，可在此手动输入")
                    .style(editor_style)
                    .on_action(Event::Edit),
            )
            .width(Fill)
            .height(Fill),
        )
        .width(Fill)
        .height(Fill)
        .padding(Padding::from([10, 12]))
        .style(theme::card);

        let footer = row![
            text(&self.status).size(12).color(theme::TEXT_MUTED),
            space::horizontal(),
            button(text("去翻译").size(13))
                .padding(Padding::from([6, 12]))
                .style(theme::btn_secondary)
                .on_press(Event::Translate),
            button(text("复制").size(13))
                .padding(Padding::from([6, 14]))
                .style(theme::btn_primary)
                .on_press(Event::Copy),
            button(text("关闭").size(13))
                .padding(Padding::from([6, 12]))
                .style(theme::btn_ghost)
                .on_press(Event::Close),
        ]
        .spacing(8)
        .align_y(Center);

        container(column![editor_card, footer].spacing(10).width(Fill).height(Fill))
            .width(Fill)
            .height(Fill)
            .padding(12)
            .style(theme::canvas)
            .into()
    }
}
