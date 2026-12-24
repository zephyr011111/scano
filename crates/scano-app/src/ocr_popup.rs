use crate::{
    icons::{Icon, icon, window_controls},
    theme,
};
use iced::{
    Alignment, Center, Element, Fill, Padding,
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

impl OcrState {
    pub fn new(initial: &str, status: String) -> Self {
        Self {
            content: text_editor::Content::with_text(initial),
            status,
        }
    }

    pub fn view(&self, font_size: u8) -> Element<'_, Event> {
        let body_sz = font_size.clamp(14, 26) as f32;

        let titlebar = row![
            mouse_area(
                row![
                    text("Scano")
                        .size(theme::BRAND_COMPACT_SIZE)
                        .font(theme::ui_semibold())
                        .color(theme::INK),
                    space::horizontal().width(10),
                    text(&self.status).size(12.5).color(theme::SECONDARY),
                ]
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
            .font(theme::ui_semibold())
            .color(theme::INK);

        let editor = scrollable(
            column![
                text_editor(&self.content)
                    .id("ocr-output")
                    .size(body_sz)
                    .line_height(1.5)
                    .padding(Padding::ZERO)
                    .placeholder("未识别到文字，可在此手动输入…")
                    .style(theme::editor_style)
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

        let circle = |kind: Icon, icon_sz: f32, btn_sz: f32, primary: bool, label: &'static str, ev: Event| {
            let fg = if primary { theme::PAPER } else { theme::INK };
            let btn = button(
                container(icon(kind, icon_sz, fg))
                    .width(Fill)
                    .height(Fill)
                    .center_x(Fill)
                    .center_y(Fill),
            )
            .width(btn_sz)
            .height(btn_sz)
            .padding(0)
            .style(if primary { theme::btn_ink_circle } else { theme::btn_capsule_circle })
            .on_press(ev);
            theme::tip(btn, label, tooltip::Position::Top, 8.0)
        };

        let capsule = container(
            row![
                circle(Icon::ExternalLink, 17.5, 44.0, false, "双栏翻译", Event::Translate),
                circle(Icon::Copy, 18.5, 52.0, true, "复制文本", Event::Copy),
                circle(Icon::Close, 17.5, 44.0, false, "关闭", Event::Close),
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

        theme::wrap_window_frame(stack![content, dock])
    }
}
