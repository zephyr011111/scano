//! Minimal Lucide-style crisp vector icons rendered via `iced::widget::canvas`.
//! Zero external SVG/resvg dependencies; scales sharply at any HiDPI factor.

use iced::{
    Color, Element, Length, Point, Rectangle, Renderer, Size, Theme, mouse,
    widget::canvas::{self, Frame, Geometry, LineCap, LineJoin, Path, Stroke},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Camera,
    ScanText,
    Swap,
    Copy,
    FileText,
    Image,
    Save,
    Eye,
    EyeOff,
    Pin,
    PinFilled,
    ExternalLink,
    Close,
    Minimize,
    Maximize,
    Volume,
    Stop,
    History,
    Settings,
    Grip,
    Refresh,
    Trash,
    ChevronDown,
    #[allow(dead_code)]
    ChevronUp,
    ChevronLeft,
}

struct IconProgram {
    kind: Icon,
    color: Color,
}

impl<Message> canvas::Program<Message> for IconProgram {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry<Renderer>> {
        let mut frame = Frame::new(renderer, bounds.size());
        let s = bounds.width.min(bounds.height) / 16.0;
        let stroke = Stroke::default()
            .with_color(self.color)
            .with_width((1.55 * s).max(1.2))
            .with_line_cap(LineCap::Round)
            .with_line_join(LineJoin::Round);
        let p = |x: f32, y: f32| Point::new(x * s, y * s);
        let line = |f: &mut Frame<Renderer>, x0: f32, y0: f32, x1: f32, y1: f32| {
            f.stroke(&Path::line(p(x0, y0), p(x1, y1)), stroke);
        };
        let rect = |f: &mut Frame<Renderer>, x: f32, y: f32, w: f32, h: f32, r: f32| {
            f.stroke(
                &Path::rounded_rectangle(p(x, y), Size::new(w * s, h * s), (r * s).into()),
                stroke,
            );
        };

        match self.kind {
            Icon::Camera => {
                rect(&mut frame, 1.5, 4.5, 13.0, 9.0, 2.0);
                let mut top = canvas::path::Builder::new();
                top.move_to(p(5.2, 4.5));
                top.line_to(p(6.4, 2.6));
                top.line_to(p(9.6, 2.6));
                top.line_to(p(10.8, 4.5));
                frame.stroke(&top.build(), stroke);
                frame.stroke(&Path::circle(p(8.0, 9.0), 2.3 * s), stroke);
            }
            Icon::ScanText => {
                // Four corner brackets
                let mut b = canvas::path::Builder::new();
                b.move_to(p(2.0, 5.0));
                b.line_to(p(2.0, 2.5));
                b.line_to(p(4.5, 2.5));
                b.move_to(p(11.5, 2.5));
                b.line_to(p(14.0, 2.5));
                b.line_to(p(14.0, 5.0));
                b.move_to(p(14.0, 11.0));
                b.line_to(p(14.0, 13.5));
                b.line_to(p(11.5, 13.5));
                b.move_to(p(4.5, 13.5));
                b.line_to(p(2.0, 13.5));
                b.line_to(p(2.0, 11.0));
                frame.stroke(&b.build(), stroke);
                // Text lines
                line(&mut frame, 5.0, 6.2, 11.0, 6.2);
                line(&mut frame, 5.0, 9.0, 11.0, 9.0);
                line(&mut frame, 5.0, 11.4, 8.8, 11.4);
            }
            Icon::Swap => {
                let mut b = canvas::path::Builder::new();
                b.move_to(p(3.0, 5.5));
                b.line_to(p(13.0, 5.5));
                b.move_to(p(10.2, 2.8));
                b.line_to(p(13.0, 5.5));
                b.line_to(p(10.2, 8.2));
                b.move_to(p(13.0, 10.5));
                b.line_to(p(3.0, 10.5));
                b.move_to(p(5.8, 7.8));
                b.line_to(p(3.0, 10.5));
                b.line_to(p(5.8, 13.2));
                frame.stroke(&b.build(), stroke);
            }
            Icon::Copy => {
                rect(&mut frame, 5.5, 5.5, 8.0, 8.0, 1.5);
                let mut b = canvas::path::Builder::new();
                b.move_to(p(3.5, 10.5));
                b.line_to(p(3.0, 10.5));
                b.line_to(p(2.5, 10.0));
                b.line_to(p(2.5, 3.0));
                b.line_to(p(3.0, 2.5));
                b.line_to(p(10.0, 2.5));
                b.line_to(p(10.5, 3.0));
                b.line_to(p(10.5, 3.5));
                frame.stroke(&b.build(), stroke);
            }
            Icon::FileText => {
                rect(&mut frame, 3.0, 2.0, 10.0, 12.0, 1.6);
                line(&mut frame, 5.5, 5.8, 10.5, 5.8);
                line(&mut frame, 5.5, 8.4, 10.5, 8.4);
                line(&mut frame, 5.5, 11.0, 8.5, 11.0);
            }
            Icon::Image => {
                rect(&mut frame, 2.0, 2.5, 12.0, 11.0, 1.8);
                frame.stroke(&Path::circle(p(5.6, 6.0), 1.1 * s), stroke);
                let mut b = canvas::path::Builder::new();
                b.move_to(p(2.4, 11.6));
                b.line_to(p(6.0, 8.2));
                b.line_to(p(8.6, 10.6));
                b.line_to(p(10.6, 8.8));
                b.line_to(p(13.6, 11.6));
                frame.stroke(&b.build(), stroke);
            }
            Icon::Save => {
                let mut b = canvas::path::Builder::new();
                b.move_to(p(8.0, 2.4));
                b.line_to(p(8.0, 10.2));
                b.move_to(p(5.0, 7.4));
                b.line_to(p(8.0, 10.4));
                b.line_to(p(11.0, 7.4));
                b.move_to(p(2.5, 11.2));
                b.line_to(p(2.5, 13.0));
                b.line_to(p(13.5, 13.0));
                b.line_to(p(13.5, 11.2));
                frame.stroke(&b.build(), stroke);
            }
            Icon::Eye => {
                let mut b = canvas::path::Builder::new();
                b.move_to(p(1.5, 8.0));
                b.quadratic_curve_to(p(8.0, 2.2), p(14.5, 8.0));
                b.quadratic_curve_to(p(8.0, 13.8), p(1.5, 8.0));
                frame.stroke(&b.build(), stroke);
                frame.stroke(&Path::circle(p(8.0, 8.0), 2.0 * s), stroke);
            }
            Icon::EyeOff => {
                let mut b = canvas::path::Builder::new();
                b.move_to(p(1.5, 8.0));
                b.quadratic_curve_to(p(8.0, 2.2), p(14.5, 8.0));
                b.quadratic_curve_to(p(8.0, 13.8), p(1.5, 8.0));
                frame.stroke(&b.build(), stroke);
                frame.stroke(&Path::circle(p(8.0, 8.0), 2.0 * s), stroke);
                line(&mut frame, 2.5, 2.5, 13.5, 13.5);
            }
            Icon::Pin => {
                let mut b = canvas::path::Builder::new();
                b.move_to(p(9.6, 2.4));
                b.line_to(p(13.6, 6.4));
                b.line_to(p(11.2, 8.0));
                b.line_to(p(10.0, 10.8));
                b.line_to(p(5.2, 6.0));
                b.line_to(p(8.0, 4.8));
                b.close();
                frame.stroke(&b.build(), stroke);
                line(&mut frame, 7.6, 8.4, 2.6, 13.4);
            }
            Icon::PinFilled => {
                let mut b = canvas::path::Builder::new();
                b.move_to(p(9.6, 2.4));
                b.line_to(p(13.6, 6.4));
                b.line_to(p(11.2, 8.0));
                b.line_to(p(10.0, 10.8));
                b.line_to(p(5.2, 6.0));
                b.line_to(p(8.0, 4.8));
                b.close();
                let head = b.build();
                frame.fill(&head, self.color);
                frame.stroke(&head, stroke);
                line(&mut frame, 7.6, 8.4, 2.6, 13.4);
            }
            Icon::ExternalLink => {
                let mut b = canvas::path::Builder::new();
                b.move_to(p(9.5, 2.5));
                b.line_to(p(13.5, 2.5));
                b.line_to(p(13.5, 6.5));
                b.move_to(p(7.2, 8.8));
                b.line_to(p(13.5, 2.5));
                b.move_to(p(12.2, 9.2));
                b.line_to(p(12.2, 13.0));
                b.line_to(p(3.0, 13.0));
                b.line_to(p(3.0, 3.8));
                b.line_to(p(6.8, 3.8));
                frame.stroke(&b.build(), stroke);
            }
            Icon::Close => {
                line(&mut frame, 3.6, 3.6, 12.4, 12.4);
                line(&mut frame, 12.4, 3.6, 3.6, 12.4);
            }
            Icon::Minimize => {
                line(&mut frame, 3.2, 8.2, 12.8, 8.2);
            }
            Icon::Maximize => {
                rect(&mut frame, 3.2, 3.2, 9.6, 9.6, 1.8);
            }
            Icon::Volume => {
                let mut b = canvas::path::Builder::new();
                b.move_to(p(2.5, 6.2));
                b.line_to(p(5.2, 6.2));
                b.line_to(p(8.4, 3.4));
                b.line_to(p(8.4, 12.6));
                b.line_to(p(5.2, 9.8));
                b.line_to(p(2.5, 9.8));
                b.close();
                frame.stroke(&b.build(), stroke);
                let mut w = canvas::path::Builder::new();
                w.move_to(p(10.8, 5.8));
                w.quadratic_curve_to(p(12.4, 8.0), p(10.8, 10.2));
                w.move_to(p(12.8, 4.0));
                w.quadratic_curve_to(p(15.0, 8.0), p(12.8, 12.0));
                frame.stroke(&w.build(), stroke);
            }
            Icon::Stop => {
                frame.fill(
                    &Path::rounded_rectangle(p(4.0, 4.0), Size::new(8.0 * s, 8.0 * s), (1.8 * s).into()),
                    self.color,
                );
            }
            Icon::History => {
                frame.stroke(&Path::circle(p(8.2, 8.2), 5.3 * s), stroke);
                line(&mut frame, 8.2, 5.2, 8.2, 8.4);
                line(&mut frame, 8.2, 8.4, 10.6, 9.8);
            }
            Icon::Settings => {
                // Smooth closed-contour 6-tooth Lucide-style gear outline + center bore
                let mut b = canvas::path::Builder::new();
                let n = 6usize;
                let r_out = 6.3_f32;
                let r_in = 4.55_f32;
                let step = std::f32::consts::TAU / (n as f32);
                for i in 0..n {
                    let base = (i as f32) * step - std::f32::consts::FRAC_PI_2;
                    let a0 = base - 0.22;
                    let a1 = base + 0.22;
                    let a2 = base + 0.36;
                    let a3 = base + step - 0.36;
                    let pt = |r: f32, a: f32| p(8.0 + r * a.cos(), 8.0 + r * a.sin());
                    if i == 0 {
                        b.move_to(pt(r_out, a0));
                    } else {
                        b.line_to(pt(r_out, a0));
                    }
                    b.line_to(pt(r_out, a1));
                    b.line_to(pt(r_in, a2));
                    b.line_to(pt(r_in, a3));
                }
                b.close();
                frame.stroke(&b.build(), stroke);
                frame.stroke(&Path::circle(p(8.0, 8.0), 2.0 * s), stroke);
            }
            Icon::Grip => {
                let r = 1.05 * s;
                for &x in &[5.8, 10.2] {
                    for &y in &[4.0, 8.0, 12.0] {
                        frame.fill(&Path::circle(p(x, y), r), self.color);
                    }
                }
            }
            Icon::Refresh => {
                let mut b = canvas::path::Builder::new();
                b.move_to(p(13.2, 7.6));
                b.quadratic_curve_to(p(12.8, 3.0), p(8.0, 2.8));
                b.quadratic_curve_to(p(4.2, 2.8), p(3.1, 6.0));
                b.move_to(p(11.0, 2.4));
                b.line_to(p(13.2, 5.0));
                b.line_to(p(10.4, 5.6));
                b.move_to(p(2.8, 8.4));
                b.quadratic_curve_to(p(3.2, 13.0), p(8.0, 13.2));
                b.quadratic_curve_to(p(11.8, 13.2), p(12.9, 10.0));
                b.move_to(p(5.0, 13.6));
                b.line_to(p(2.8, 11.0));
                b.line_to(p(5.6, 10.4));
                frame.stroke(&b.build(), stroke);
            }
            Icon::Trash => {
                line(&mut frame, 2.6, 4.4, 13.4, 4.4);
                line(&mut frame, 6.0, 2.6, 10.0, 2.6);
                let mut b = canvas::path::Builder::new();
                b.move_to(p(4.2, 4.4));
                b.line_to(p(4.8, 13.0));
                b.line_to(p(11.2, 13.0));
                b.line_to(p(11.8, 4.4));
                frame.stroke(&b.build(), stroke);
                line(&mut frame, 6.8, 7.0, 6.8, 10.8);
                line(&mut frame, 9.2, 7.0, 9.2, 10.8);
            }
            Icon::ChevronDown => {
                let mut b = canvas::path::Builder::new();
                b.move_to(p(4.0, 6.0));
                b.line_to(p(8.0, 10.2));
                b.line_to(p(12.0, 6.0));
                frame.stroke(&b.build(), stroke);
            }
            Icon::ChevronUp => {
                let mut b = canvas::path::Builder::new();
                b.move_to(p(4.0, 10.0));
                b.line_to(p(8.0, 5.8));
                b.line_to(p(12.0, 10.0));
                frame.stroke(&b.build(), stroke);
            }
            Icon::ChevronLeft => {
                let mut b = canvas::path::Builder::new();
                b.move_to(p(10.0, 4.0));
                b.line_to(p(5.8, 8.0));
                b.line_to(p(10.0, 12.0));
                frame.stroke(&b.build(), stroke);
            }
        }

        vec![frame.into_geometry()]
    }
}

pub fn icon<'a, Message: 'a>(kind: Icon, size: f32, color: Color) -> Element<'a, Message> {
    canvas::Canvas::new(IconProgram { kind, color })
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .into()
}

/// Uniform 32×32px rounded-square ghost icon button for integrated frameless titlebars.
pub fn bar_btn<'a, Message: Clone + 'a>(
    kind: Icon,
    icon_size: f32,
    color: Color,
    on_press: Option<Message>,
) -> iced::widget::Button<'a, Message> {
    use iced::widget::{button, container};
    button(
        container(icon(kind, icon_size, color))
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .center_y(Length::Fill),
    )
    .width(Length::Fixed(32.0))
    .height(Length::Fixed(32.0))
    .padding(0)
    .style(crate::theme::btn_icon_ghost)
    .on_press_maybe(on_press)
}

/// Standard frameless window control cluster (minimize / maximize / close),
/// strictly sized at 34×34px each with 15px centered glyphs.
pub fn window_controls<'a, Message: Clone + 'a>(
    on_min: Message,
    on_max: Message,
    on_close: Message,
    with_sep: bool,
) -> Element<'a, Message> {
    use iced::{Alignment::Center, widget::{container, row, text}};
    let glyph = crate::theme::GLYPH;
    let mut r = row![].spacing(2).align_y(Center);
    if with_sep {
        r = r
            .push(
                container(text(""))
                    .width(Length::Fixed(1.0))
                    .height(Length::Fixed(16.0))
                    .style(crate::theme::divider),
            )
            .push(container(text("")).width(Length::Fixed(4.0)));
    }
    r.push(bar_btn(Icon::Minimize, 15.0, glyph, Some(on_min)))
        .push(bar_btn(Icon::Maximize, 14.0, glyph, Some(on_max)))
        .push(bar_btn(Icon::Close, 15.0, glyph, Some(on_close)))
        .into()
}
