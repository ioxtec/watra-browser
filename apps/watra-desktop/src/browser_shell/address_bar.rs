use super::{
    BrowserShell, address_display,
    chrome::{self, Icon, Tooltip},
    content_blocking,
};
use crate::address_layout::{
    ADDRESS_FONT_SIZE, ADDRESS_ICON_INSET, BAR_HEIGHT, BAR_TOP, HorizontalBounds,
};
use gpui::{prelude::*, *};

pub(super) fn render(
    shell: &mut BrowserShell,
    bounds: HorizontalBounds,
    cx: &mut Context<BrowserShell>,
) -> impl IntoElement {
    let palette = shell.chrome();
    let blank = shell.address_editor_url.is_empty();
    let insecure = shell.address_editor_url.starts_with("http://");
    let (icon, icon_color) = if blank {
        (Icon::Search, palette.dim)
    } else if insecure {
        (Icon::Insecure, shell.chrome_accent())
    } else {
        (Icon::Site, shell.chrome_accent())
    };
    let title = if blank {
        shell.localization.text("address-placeholder")
    } else {
        address_display::location_label(&shell.address_editor_url)
    };
    let title = if shell.is_private() {
        format!("{} · {title}", shell.localization.text("private-badge"))
    } else {
        title
    };
    let hover = shell.address_hover_progress;
    let full_address = shell.address_url.clone();
    let show_shortcut = blank && !shell.address_editing.get() && bounds.width >= 275.;
    let ad_block = content_blocking::address_control(shell, bounds, cx);
    let show_site_icon = ad_block.is_none() || bounds.width >= 110.;
    div()
        .id("address-bar")
        .absolute()
        .left(px(bounds.left))
        .top(px(BAR_TOP))
        .w(px(bounds.width))
        .h(px(BAR_HEIGHT))
        .pl(px(ADDRESS_ICON_INSET - 1.))
        .pr(px(if show_shortcut {
            42.
        } else if ad_block.is_some() {
            3.
        } else {
            10.
        }))
        .rounded(px(7.))
        .border_1()
        .border_color(chrome::tint(shell.chrome_accent(), 0.20 + hover * 0.2))
        .bg(chrome::tint(palette.background, 0.76 + hover * 0.16))
        .flex()
        .items_center()
        .cursor_pointer()
        .when(!blank && !shell.address_editing.get(), |bar| {
            bar.tooltip(move |_, cx| {
                let label = full_address.chars().take(96).collect::<String>();
                cx.new(|_| Tooltip(label, palette)).into()
            })
        })
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|shell, _, _, cx| {
                cx.stop_propagation();
                shell.focus_address();
                cx.notify();
            }),
        )
        .child(
            div()
                .opacity(if shell.address_editing.get() { 0. } else { 1. })
                .flex()
                .flex_1()
                .min_w(px(0.))
                .items_center()
                .gap(px(5.))
                .when(show_site_icon, |bar| {
                    bar.child(
                        div()
                            .flex_shrink_0()
                            .child(chrome::icon(icon, rgb(icon_color))),
                    )
                })
                .child(
                    div()
                        .min_w(px(0.))
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_size(px(ADDRESS_FONT_SIZE))
                        .text_color(rgb(if blank { palette.muted } else { palette.text }))
                        .child(title),
                ),
        )
        .children(ad_block)
        .when(show_shortcut, |bar| {
            bar.child(
                div()
                    .absolute()
                    .right(px(9.))
                    .px(px(4.))
                    .rounded(px(4.))
                    .bg(rgba(palette.hover))
                    .text_size(px(10.))
                    .text_color(rgb(palette.muted))
                    .child("⌘L"),
            )
        })
}
