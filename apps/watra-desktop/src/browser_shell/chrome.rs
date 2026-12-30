use crate::chrome_theme::ChromePalette;
use gpui::{prelude::*, *};

pub(super) fn tint(color: u32, opacity: f32) -> Hsla {
    Hsla::from(rgb(color)).opacity(opacity)
}

pub(super) struct Tooltip(pub(super) String, pub(super) ChromePalette);

impl Render for Tooltip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_2()
            .py_1()
            .rounded_md()
            .bg(rgb(self.1.panel))
            .border_1()
            .border_color(rgba(self.1.line))
            .text_sm()
            .text_color(rgb(self.1.text))
            .child(self.0.clone())
    }
}

#[derive(Clone, Copy)]
pub(super) enum Icon {
    Back,
    Forward,
    ChevronLeft,
    ChevronRight,
    Reload,
    Sidebar,
    Focus,
    Settings,
    Menu,
    Terminal,
    Search,
    Site,
    AdBlock { allowed: bool },
    Insecure,
    Tab,
    Split,
    Pin,
    AudioMuted,
    Close,
    Add,
}

pub(super) fn icon(icon: Icon, color: impl Into<Hsla>) -> impl IntoElement {
    let color = color.into();
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let scale = window.scale_factor();
            let snap = |value: Pixels| px((f32::from(value) * scale).round() / scale);
            let origin = bounds.origin.map(snap);
            let p = |x: f32, y: f32| origin + point(px(x), px(y));
            let mut path = PathBuilder::stroke(snap(px(1.5)));
            match icon {
                Icon::Back | Icon::Forward | Icon::ChevronLeft | Icon::ChevronRight => {
                    let x = |x| {
                        if matches!(icon, Icon::Forward | Icon::ChevronRight) {
                            16. - x
                        } else {
                            x
                        }
                    };
                    path.move_to(p(x(8.), 3.5));
                    path.line_to(p(x(3.5), 8.));
                    path.line_to(p(x(8.), 12.5));
                    if matches!(icon, Icon::Back | Icon::Forward) {
                        path.move_to(p(x(4.), 8.));
                        path.line_to(p(x(13.), 8.));
                    }
                }
                Icon::Reload => {
                    path.move_to(p(12.5, 5.));
                    path.cubic_bezier_to(p(8., 2.75), p(11.25, 3.5), p(10., 2.75));
                    path.cubic_bezier_to(p(8., 13.25), p(1., 2.75), p(1., 13.25));
                    path.cubic_bezier_to(p(13., 9.5), p(10.5, 13.25), p(12.25, 11.75));
                    path.move_to(p(13., 2.));
                    path.line_to(p(13., 5.75));
                    path.line_to(p(9.25, 5.75));
                }
                Icon::Focus => {
                    for (left, top, sx, sy) in [
                        (2.5, 2.5, 1., 1.),
                        (13.5, 2.5, -1., 1.),
                        (2.5, 13.5, 1., -1.),
                        (13.5, 13.5, -1., -1.),
                    ] {
                        path.move_to(p(left, top + 3.5 * sy));
                        path.line_to(p(left, top));
                        path.line_to(p(left + 3.5 * sx, top));
                    }
                }
                Icon::Sidebar => {
                    path.move_to(p(3.5, 3.));
                    path.line_to(p(12.5, 3.));
                    path.curve_to(p(14.5, 5.), p(14.5, 3.));
                    path.line_to(p(14.5, 11.));
                    path.curve_to(p(12.5, 13.), p(14.5, 13.));
                    path.line_to(p(3.5, 13.));
                    path.curve_to(p(1.5, 11.), p(1.5, 13.));
                    path.line_to(p(1.5, 5.));
                    path.curve_to(p(3.5, 3.), p(1.5, 3.));
                    path.move_to(p(5.75, 3.5));
                    path.line_to(p(5.75, 12.5));
                }
                Icon::Settings => {
                    let polar = |angle: f32, r: f32| p(8. + angle.cos() * r, 8. + angle.sin() * r);
                    let step = std::f32::consts::TAU / 8.;
                    path.move_to(polar(-0.3 * step, 5.));
                    for tooth in 0..8 {
                        for (offset, radius) in [(-0.14, 6.7), (0.14, 6.7), (0.3, 5.), (0.7, 5.)] {
                            path.line_to(polar((tooth as f32 + offset) * step, radius));
                        }
                    }
                    path.close();
                    path.move_to(p(10., 8.));
                    for i in 1..16 {
                        path.line_to(polar(i as f32 * step / 2., 2.));
                    }
                    path.close();
                }
                Icon::Menu => {
                    for x in [3., 8., 13.] {
                        path.move_to(p(x - 0.5, 8.));
                        path.line_to(p(x + 0.5, 8.));
                    }
                }
                Icon::Terminal => {
                    path.move_to(p(2., 4.));
                    path.line_to(p(6., 8.));
                    path.line_to(p(2., 12.));
                    path.move_to(p(8., 12.));
                    path.line_to(p(14., 12.));
                }
                Icon::Search => {
                    circle(&mut path, p, 7., 7., 4.3);
                    path.move_to(p(10.2, 10.2));
                    path.line_to(p(13.6, 13.6));
                }
                Icon::Site => {
                    circle(&mut path, p, 8., 8., 5.5);
                    path.move_to(p(2.5, 8.));
                    path.line_to(p(13.5, 8.));
                    path.move_to(p(8., 2.5));
                    path.cubic_bezier_to(p(8., 13.5), p(4.3, 5.5), p(4.3, 10.5));
                    path.cubic_bezier_to(p(8., 2.5), p(11.7, 10.5), p(11.7, 5.5));
                }
                Icon::AdBlock { allowed } => {
                    path.move_to(p(8., 2.));
                    path.line_to(p(13., 4.));
                    path.line_to(p(13., 8.));
                    path.curve_to(p(8., 14.), p(13., 11.));
                    path.curve_to(p(3., 8.), p(3., 11.));
                    path.line_to(p(3., 4.));
                    path.close();
                    if allowed {
                        path.move_to(p(2., 14.));
                        path.line_to(p(14., 2.));
                    } else {
                        path.move_to(p(5.5, 8.));
                        path.line_to(p(7.25, 9.75));
                        path.line_to(p(10.5, 6.25));
                    }
                }
                Icon::Insecure => {
                    path.move_to(p(8., 2.2));
                    path.line_to(p(14.5, 13.));
                    path.line_to(p(1.5, 13.));
                    path.close();
                    path.move_to(p(8., 5.8));
                    path.line_to(p(8., 9.));
                    path.move_to(p(8., 10.5));
                    path.line_to(p(8., 11.3));
                }
                Icon::Tab => {
                    path.move_to(p(4., 3.));
                    path.line_to(p(12., 3.));
                    path.curve_to(p(13., 4.), p(13., 3.));
                    path.line_to(p(13., 12.));
                    path.curve_to(p(12., 13.), p(13., 13.));
                    path.line_to(p(4., 13.));
                    path.curve_to(p(3., 12.), p(3., 13.));
                    path.line_to(p(3., 4.));
                    path.curve_to(p(4., 3.), p(3., 3.));
                    path.move_to(p(3., 6.));
                    path.line_to(p(13., 6.));
                }
                Icon::Split => {
                    path.move_to(p(2., 4.));
                    path.line_to(p(14., 4.));
                    path.line_to(p(14., 12.));
                    path.line_to(p(2., 12.));
                    path.close();
                    path.move_to(p(8., 4.));
                    path.line_to(p(8., 12.));
                }
                Icon::Pin => {
                    path.move_to(p(5., 3.));
                    path.line_to(p(11., 3.));
                    path.line_to(p(10., 7.));
                    path.line_to(p(12., 9.));
                    path.line_to(p(12., 10.));
                    path.line_to(p(4., 10.));
                    path.line_to(p(4., 9.));
                    path.line_to(p(6., 7.));
                    path.close();
                    path.move_to(p(8., 10.));
                    path.line_to(p(8., 14.));
                }
                Icon::AudioMuted => {
                    path.move_to(p(2., 6.));
                    path.line_to(p(5., 6.));
                    path.line_to(p(8.5, 3.5));
                    path.line_to(p(8.5, 12.5));
                    path.line_to(p(5., 10.));
                    path.line_to(p(2., 10.));
                    path.close();
                    path.move_to(p(11., 6.));
                    path.line_to(p(14., 10.));
                    path.move_to(p(14., 6.));
                    path.line_to(p(11., 10.));
                }
                Icon::Close => {
                    path.move_to(p(4.75, 4.75));
                    path.line_to(p(11.25, 11.25));
                    path.move_to(p(11.25, 4.75));
                    path.line_to(p(4.75, 11.25));
                }
                Icon::Add => {
                    path.move_to(p(3.5, 8.));
                    path.line_to(p(12.5, 8.));
                    path.move_to(p(8., 3.5));
                    path.line_to(p(8., 12.5));
                }
            }
            if let Ok(path) = path.build() {
                window.paint_path(path, color);
            }
        },
    )
    .size(px(16.))
}

fn circle(
    path: &mut PathBuilder,
    point: impl Fn(f32, f32) -> Point<Pixels>,
    x: f32,
    y: f32,
    r: f32,
) {
    path.move_to(point(x + r, y));
    for step in 1..24 {
        let angle = std::f32::consts::TAU * step as f32 / 24.;
        path.line_to(point(x + r * angle.cos(), y + r * angle.sin()));
    }
    path.close();
}
