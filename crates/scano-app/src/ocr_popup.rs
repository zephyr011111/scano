use crate::{
    icons::{Icon, icon},
    theme,
};
use iced::{
    Background, Border, Center, Color, Element, Fill, Font, Padding, font,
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
        selection: Color::from_rgba(theme::ACCENT.r, theme::ACCENT.g, theme::ACCENT.b, 0.20),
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
        let header = row![
            icon(Icon::ScanText, 16.0, theme::ACCENT),
            text("截图识字")
                .size(15)
                .font(Font {
                    weight: font::Weight::Semibold,
                    ..Font::DEFAULT
                })
                .color(theme::TEXT_PRIMARY),
            space::horizontal(),
            text(&self.status).size(12).color(theme::TEXT_MUTED),
        ]
        .spacing(8)
        .align_y(Center);

        let editor_card = container(
            scrollable(
                text_editor(&self.content)
                    .id("ocr-output")
                    .size(15)
                    .line_height(1.55)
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
        .padding(Padding::from([14, 16]))
        .style(theme::card);

        let footer = row![
            space::horizontal(),
            button(
                row![
                    icon(Icon::ExternalLink, 14.0, theme::TEXT_PRIMARY),
                    text("双栏翻译").size(13).color(theme::TEXT_PRIMARY),
                ]
                .spacing(6)
                .align_y(Center),
            )
            .padding(Padding::from([7, 13]))
            .style(theme::btn_secondary)
            .on_press(Event::Translate),
            button(
                row![
                    icon(Icon::Copy, 14.0, Color::WHITE),
                    text("复制文本").size(13).color(Color::WHITE),
                ]
                .spacing(6)
                .align_y(Center),
            )
            .padding(Padding::from([7, 15]))
            .style(theme::btn_primary)
            .on_press(Event::Copy),
            button(text("关闭").size(13))
                .padding(Padding::from([7, 12]))
                .style(theme::btn_ghost)
                .on_press(Event::Close),
        ]
        .spacing(8)
        .align_y(Center);

        container(
            column![header, editor_card, footer]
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
