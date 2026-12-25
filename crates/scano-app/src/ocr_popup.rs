use crate::{
    icons::{Icon, icon, window_controls},
    theme,
};
use iced::{
    Center, Element, Fill, Padding,
    widget::{
        Space, button, column, container, mouse_area, row, scrollable, stack, text, text_editor,
    },
};

#[derive(Clone, Debug)]
pub enum Event {
    Edit(text_editor::Action),
    Copy,
    Translate,
    Close,
    DragWindow,
    MinimizeWindow,
    MaximizeWindow,
    ShowWindowMenu,
}

pub struct OcrState {
    pub content: text_editor::Content,
    pub status: String,
}

impl OcrState {
    pub fn new(initial: &str, status: String) -> Self {
        Self {
            content: text_editor::Content::with_text(initial),
            status,
        }
    }

    pub fn view(&self, font_size: u8) -> Element<'_, Event> {
        let body_sz = font_size.clamp(14, 26) as f32;
        let char_count = self.content.text().chars().count();

        let titlebar = row![
            mouse_area(
                row![
                    text("Scano")
                        .size(theme::BRAND_COMPACT_SIZE)
                        .font(theme::ui_semibold())
                        .color(theme::INK),
                    text("·").size(13).color(theme::TERTIARY),
                    text("截图识字").size(13).color(theme::TEXT_SECONDARY),
                ]
                .spacing(6)
                .padding(Padding::from([0, 4]))
                .align_y(Center),
            )
            .on_press(Event::DragWindow)
            .on_double_click(Event::MaximizeWindow)
            .on_right_press(Event::ShowWindowMenu),
            theme::drag_strip(Event::DragWindow, Event::MaximizeWindow, Event::ShowWindowMenu),
            window_controls(
                Event::MinimizeWindow,
                Event::MaximizeWindow,
                Event::Close,
                false,
            ),
        ]
        .height(40)
        .padding(Padding {
            top: 6.0,
            right: 10.0,
            bottom: 0.0,
            left: 16.0,
        })
        .align_y(Center);

        let editor = scrollable(
            text_editor(&self.content)
                .id("ocr-output")
                .size(body_sz)
                .line_height(1.5)
                .padding(Padding {
                    top: 14.0,
                    right: 14.0,
                    bottom: 14.0,
                    left: 16.0,
                })
                .placeholder("未识别到文字，可在此手动输入…")
                .style(theme::editor_style)
                .on_action(Event::Edit),
        )
        .width(Fill)
        .height(Fill)
        .direction(theme::slim_scrollbar_dir())
        .style(theme::scrollable);

        let footer_left = if self.status.is_empty() {
            text(format!("{char_count} 字")).size(12).color(theme::TEXT_MUTED)
        } else {
            text(format!("{char_count} 字 · {}", self.status))
                .size(12)
                .color(theme::TEXT_MUTED)
        };

        let footer = container(
            row![
                footer_left,
                Space::new().width(Fill),
                button(
                    row![
                        icon(Icon::ExternalLink, 13.5, theme::INK),
                        text("双栏翻译").size(12.5).color(theme::INK),
                    ]
                    .spacing(6)
                    .align_y(Center),
                )
                .padding(Padding::from([6, 12]))
                .style(theme::btn_secondary)
                .on_press(Event::Translate),
                button(
                    row![
                        icon(Icon::Copy, 13.5, iced::Color::WHITE),
                        text("复制文本").size(12.5).color(iced::Color::WHITE),
                    ]
                    .spacing(6)
                    .align_y(Center),
                )
                .padding(Padding::from([6, 14]))
                .style(theme::btn_primary)
                .on_press(Event::Copy),
            ]
            .spacing(8)
            .align_y(Center),
        )
        .width(Fill)
        .height(44)
        .padding(Padding::from([0, 14]))
        .align_y(Center);

        let card = container(column![editor, theme::card_divider(), footer].width(Fill).height(Fill))
            .width(Fill)
            .height(Fill)
            .style(theme::workspace_card);

        let body = container(card)
            .width(Fill)
            .height(Fill)
            .padding(Padding {
                top: 2.0,
                right: 12.0,
                bottom: 12.0,
                left: 12.0,
            });

        theme::wrap_window_frame(stack![column![titlebar, body].width(Fill).height(Fill)])
    }
}
