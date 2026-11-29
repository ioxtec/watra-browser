use super::{BrowserShell, effective_sidebar_width};
use crate::address_layout;
use gpui::prelude::*;
use gpui::*;
use std::time::Duration;

#[derive(Clone, Copy)]
enum AddressIcon {
    Site,
    Lock,
}

fn icon(icon: AddressIcon) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let mut path = PathBuilder::stroke(px(1.2));
            let point = |x: f32, y: f32| bounds.origin + point(px(x), px(y));
            match icon {
                AddressIcon::Site => {
                    for index in 0..=32 {
                        let angle = index as f32 / 32. * std::f32::consts::TAU;
                        let p = point(8. + 6. * angle.cos(), 8. + 6. * angle.sin());
                        if index == 0 {
                            path.move_to(p);
                        } else {
                            path.line_to(p);
                        }
                    }
                    path.move_to(point(2., 8.));
                    path.line_to(point(14., 8.));
                    for index in 0..=16 {
                        let angle = index as f32 / 16. * std::f32::consts::PI;
                        let p = point(8. + 3. * (angle * 2.).cos(), 8. + 6. * angle.cos());
                        if index == 0 {
                            path.move_to(p);
                        } else {
                            path.line_to(p);
                        }
                    }
                }
                AddressIcon::Lock => {
                    for index in 0..=12 {
                        let angle =
                            std::f32::consts::PI + index as f32 / 12. * std::f32::consts::PI;
                        let p = point(8. + 3.5 * angle.cos(), 6. + 3.5 * angle.sin());
                        if index == 0 {
                            path.move_to(p);
                        } else {
                            path.line_to(p);
                        }
                    }
                    path.move_to(point(4.5, 6.));
                    path.line_to(point(4.5, 3.));
                    path.line_to(point(11.5, 3.));
                    path.line_to(point(11.5, 6.));
                    path.move_to(point(3., 6.));
                    path.line_to(point(13., 6.));
                    path.line_to(point(13., 13.));
                    path.line_to(point(3., 13.));
                    path.line_to(point(3., 6.));
                }
            }
            if let Ok(path) = path.build() {
                window.paint_path(path, rgb(0xb8bec8));
            }
        },
    )
    .size(px(16.))
}

/// Renders the idle address display, independently positioned over the CEF area.
pub(super) fn render(
    shell: &mut BrowserShell,
    window: &Window,
    cx: &mut Context<BrowserShell>,
) -> impl IntoElement {
    let viewport_width = f32::from(window.viewport_size().width);
    let sidebar_width =
        effective_sidebar_width(shell.sidebar_open, shell.sidebar_width, viewport_width);
    let geometry = address_layout::address_bar(viewport_width, sidebar_width);

    let editing = shell.address_editing.get();
    let hovered = shell.address_hovered;
    let address_url = shell.address_url.clone();
    let placeholder = shell.localization.text("address-placeholder");
    let secure = address_url.starts_with("https://");
    let hover_generation = shell.address_hover_generation;

    div()
        .id("address-bar")
        .absolute()
        .left(px(geometry.left))
        .top(px(address_layout::BAR_TOP))
        .w(px(geometry.width))
        .h(px(address_layout::BAR_HEIGHT))
        .px_2()
        .rounded_md()
        .bg(rgba(0x292d3214))
        .flex()
        .items_center()
        .gap_2()
        .cursor_pointer()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                this.focus_address();
                cx.notify();
            }),
        )
        .when(!editing, |bar| {
            bar.child(icon(AddressIcon::Site))
                .when(secure, |bar| bar.child(icon(AddressIcon::Lock)))
                .child(
                    div()
                        .flex_1()
                        .overflow_hidden()
                        // Long URLs must stay on one line; GPUI's macOS wrapper can split UTF-8.
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_size(px(13.))
                        .text_color(rgb(if address_url == placeholder {
                            0x9da5b0
                        } else {
                            0xc4c8cf
                        }))
                        .child(address_url),
                )
        })
        .with_animation(
            ("address-hover", hover_generation),
            Animation::new(Duration::from_millis(150)).with_easing(|delta| {
                if delta < 0.5 {
                    2. * delta * delta
                } else {
                    1. - (-2. * delta + 2.).powi(2) / 2.
                }
            }),
            move |bar, progress| {
                let hover_opacity = if hover_generation == 0 {
                    0.
                } else if hovered {
                    progress
                } else {
                    1. - progress
                };
                let alpha =
                    (0x14 as f32 + hover_opacity.clamp(0., 1.) * (0x55 - 0x14) as f32) as u32;
                bar.bg(rgba(0x292d3200 | alpha))
            },
        )
}
