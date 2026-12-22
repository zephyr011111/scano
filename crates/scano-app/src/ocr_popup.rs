use crate::{
    icons::{Icon, icon, window_controls},
    theme::{self, Tide},
};
use iced::{
    Alignment, Background, Border, Center, Color, Element, Fill, Padding,
    widget::{
        button, column, container, mouse_area, row, scrollable, space, stack, text, text_editor,
        tooltip,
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

impl OcrState {
    pub fn new(initial: &str, status: String) -> Self {
        Self {
            content: text_editor::Content::with_text(initial),
            status,
        }
    }

    pub fn view(&self, font_size: u8) -> Element<'_, Event> {
        let body_sz = font_size.clamp(17, 26) as f32;
        let tide_bg = container(
            container(text(""))
                .width(Fill)
                .height(140.0)
                .style(theme::tide_layer(Tide::Idle)),
        )
        .width(Fill)
        .height(Fill)
        .align_y(Alignment::End);

        let drag_strip = mouse_area(container(text("")).width(Fill).height(Fill))
            .on_press(Event::DragWindow)
            .on_double_click(Event::MaximizeWindow)
            .on_right_press(Event::ShowWindowMenu);

        let titlebar = row![
            mouse_area(
                row![
                    text("Scano")
                        .size(theme::BRAND_COMPACT_SIZE)
                        .font(theme::serif_semibold())
                        .color(theme::INK),
                    space::horizontal().width(10),
                    text(&self.status).size(12.5).color(theme::SECONDARY),
                ]
                .align_y(Center),
            )
            .on_press(Event::DragWindow)
            .on_double_click(Event::MaximizeWindow)
            .on_right_press(Event::ShowWindowMenu),
            drag_strip,
            window_controls(
                Event::MinimizeWindow,
                Event::MaximizeWindow,
                Event::Close,
                false,
            ),
        ]
        .height(44)
        .padding(Padding {
            top: 8.0,
            right: 12.0,
            bottom: 0.0,
            left: 24.0,
        })
        .align_y(Center);

        let header = text("截图识字")
            .size(24)
            .font(theme::serif_semibold())
            .color(theme::INK);

        let editor = scrollable(
            column![
                text_editor(&self.content)
                    .id("ocr-output")
                    .font(theme::serif())
                    .size(body_sz)
                    .line_height(1.5)
                    .padding(Padding::ZERO)
                    .placeholder("未识别到文字，可在此手动输入…")
                    .style(editor_style)
                    .on_action(Event::Edit),
                container(text("")).height(100),
            ]
            .width(Fill),
        )
        .width(Fill)
        .height(Fill)
        .direction(theme::slim_scrollbar_dir())
        .style(theme::scrollable);

        let body = container(column![header, editor].spacing(12).width(Fill).height(Fill))
            .width(Fill)
            .height(Fill)
            .padding(Padding {
                top: 8.0,
                right: 26.0,
                bottom: 0.0,
                left: 26.0,
            });
        let content = column![titlebar, body].width(Fill).height(Fill);

        let capsule = container(
            row![
                tip_top(
                    button(
                        container(icon(Icon::ExternalLink, 17.5, theme::INK))
                            .width(Fill)
                            .height(Fill)
                            .center_x(Fill)
                            .center_y(Fill),
                    )
                    .width(44)
                    .height(44)
                    .padding(0)
                    .style(theme::btn_capsule_circle)
                    .on_press(Event::Translate)
                    .into(),
                    "双栏翻译",
                ),
                tip_top(
                    button(
                        container(icon(Icon::Copy, 18.5, theme::PAPER))
                            .width(Fill)
                            .height(Fill)
                            .center_x(Fill)
                            .center_y(Fill),
                    )
                    .width(52)
                    .height(52)
                    .padding(0)
                    .style(theme::btn_ink_circle)
                    .on_press(Event::Copy)
                    .into(),
                    "复制文本",
                ),
                tip_top(
                    button(
                        container(icon(Icon::Close, 17.5, theme::INK))
                            .width(Fill)
                            .height(Fill)
                            .center_x(Fill)
                            .center_y(Fill),
                    )
                    .width(44)
                    .height(44)
                    .padding(0)
                    .style(theme::btn_capsule_circle)
                    .on_press(Event::Close)
                    .into(),
                    "关闭",
                ),
            ]
            .spacing(14)
            .align_y(Center),
        )
        .padding(5)
        .style(theme::capsule_shell);

        let dock = container(capsule)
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

        container(stack![tide_bg, content, dock])
            .width(Fill)
            .height(Fill)
            .padding(if cfg!(windows) { 0 } else { 1 })
            .style(theme::window_frame)
            .into()
    }
}
