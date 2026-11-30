use super::{
    BrowserShell,
    chrome::{self, Icon, Tooltip},
    spaces,
};
use crate::address_layout::{PAGE_INSET, PAGE_RADIUS};
use gpui::{prelude::*, *};
use std::time::Duration;

mod pinned;

pub(super) fn render(
    shell: &BrowserShell,
    sidebar_width: f32,
    viewport_width: f32,
    cx: &mut Context<BrowserShell>,
) -> impl IntoElement {
    let full_width = shell.sidebar_full_width(viewport_width);
    div()
        .flex_1()
        .min_h(px(0.))
        .flex()
        .child(
            div()
                .id("sidebar")
                .w(px(sidebar_width))
                .flex_shrink_0()
                .h_full()
                .relative()
                .overflow_hidden()
                .when(sidebar_width > 0., |sidebar| {
                    sidebar.child(
                        div()
                            .absolute()
                            .left_0()
                            .top_0()
                            .bottom_0()
                            .w(px(full_width))
                            .px(px(10.))
                            .pb(px(PAGE_INSET))
                            .flex()
                            .flex_col()
                            .opacity(shell.sidebar_progress)
                            .child(space_header(shell, cx))
                            .child(
                                div()
                                    .id("tab-list")
                                    .flex_1()
                                    .min_h(px(0.))
                                    .overflow_y_scroll()
                                    .flex()
                                    .flex_col()
                                    .gap(px(3.))
                                    .children(pinned::render(shell, full_width - 20., cx))
                                    .child(new_tab(shell, cx))
                                    .children(
                                        shell
                                            .tabs
                                            .iter()
                                            .filter(|tab| tab.pinned_url.is_none())
                                            .map(|tab| tab_row(shell, tab, cx)),
                                    ),
                            )
                            .child(spaces::dock(shell, full_width, cx))
                            .when(shell.space_picker_open, |sidebar| {
                                sidebar.child(spaces::picker(shell, cx))
                            }),
                    )
                })
                .when(
                    shell.sidebar_open && shell.sidebar_progress == 1.,
                    |sidebar| {
                        sidebar.child(
                            div()
                                .id("sidebar-divider")
                                .absolute()
                                .right_0()
                                .top_0()
                                .bottom_0()
                                .w(px(5.))
                                .cursor(CursorStyle::ResizeLeftRight)
                                .when(shell.divider_hovered || shell.resizing_sidebar, |divider| {
                                    divider.child(
                                        div()
                                            .absolute()
                                            .right_0()
                                            .top(relative(0.5))
                                            .mt(px(-16.))
                                            .w(px(2.))
                                            .h(px(32.))
                                            .rounded_full()
                                            .bg(chrome::tint(
                                                shell.appearance.theme.accent(),
                                                0.60,
                                            )),
                                    )
                                })
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |shell, event: &MouseDownEvent, _, cx| {
                                        cx.stop_propagation();
                                        shell.resize_offset =
                                            f32::from(event.position.x) - sidebar_width;
                                        shell.resizing_sidebar = true;
                                        cx.notify();
                                    }),
                                ),
                        )
                    },
                ),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .h_full()
                .px(px(PAGE_INSET))
                .pb(px(PAGE_INSET))
                .child(
                    div()
                        .size_full()
                        .rounded(px(PAGE_RADIUS))
                        .bg(rgb(shell.appearance.theme.background()))
                        .border_1()
                        .border_color(rgba(chrome::LINE))
                        .shadow_md(),
                ),
        )
}

fn space_header(shell: &BrowserShell, cx: &mut Context<BrowserShell>) -> impl IntoElement {
    let id = shell.space_id.clone();
    div()
        .id("sidebar-space")
        .h(px(33.))
        .mb(px(6.))
        .px(px(8.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap(px(8.))
        .rounded(px(8.))
        .cursor_pointer()
        .hover(|style| style.bg(rgba(chrome::HOVER)))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |shell, _, window, cx| {
                cx.stop_propagation();
                if shell.space_picker_open {
                    shell.space_picker_open = false;
                } else {
                    shell.edit_space(&id, window);
                }
                cx.notify();
            }),
        )
        .child(
            div()
                .flex_shrink_0()
                .size(px(16.))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(13.))
                .text_color(rgb(shell.appearance.theme.accent()))
                .child(shell.appearance.icon.glyph()),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .font_weight(FontWeight::MEDIUM)
                .text_size(px(12.))
                .text_color(rgb(chrome::MUTED))
                .child(shell.space_name.clone()),
        )
        .child(chrome::icon(Icon::Menu, rgb(chrome::DIM)))
}

fn new_tab(shell: &BrowserShell, cx: &mut Context<BrowserShell>) -> impl IntoElement {
    div()
        .id("new-tab")
        .h(px(34.))
        .mb(px(3.))
        .px(px(8.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap(px(8.))
        .rounded(px(8.))
        .cursor_pointer()
        .hover(|style| style.bg(rgba(chrome::HOVER)).text_color(rgb(chrome::TEXT)))
        .active(|style| style.bg(rgba(chrome::PRESSED)))
        .text_size(px(12.5))
        .text_color(rgb(chrome::MUTED))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|shell, _, window, cx| {
                cx.stop_propagation();
                shell.create_tab(window);
                cx.notify();
            }),
        )
        .child(chrome::icon(Icon::Add, rgb(chrome::MUTED)))
        .child(div().flex_1().child(shell.localization.text("new-tab")))
        .child(
            div()
                .text_size(px(10.))
                .text_color(rgb(chrome::DIM))
                .child("⌘T"),
        )
}

fn tab_row(
    shell: &BrowserShell,
    tab: &super::BrowserTab,
    cx: &mut Context<BrowserShell>,
) -> impl IntoElement + use<> {
    let id = tab.id;
    let group = SharedString::from(format!("tab-{id}"));
    let active = id == shell.active_tab;
    let accent = Hsla::from(rgb(shell.appearance.theme.accent()));
    let favicon = shell.favicons.borrow().get(&id).cloned();
    let duration = Duration::from_millis(if shell.reduce_motion { 1 } else { 145 });

    div()
        .id(ElementId::Name(group.clone()))
        .group(group.clone())
        .h(px(33.))
        .px(px(8.))
        .flex_shrink_0()
        .relative()
        .flex()
        .items_center()
        .gap(px(8.))
        .rounded(px(8.))
        .cursor_pointer()
        .when(!active, |row| {
            row.hover(|style| style.bg(rgba(chrome::HOVER)))
        })
        .text_color(rgb(if active { chrome::TEXT } else { chrome::MUTED }))
        .text_size(px(12.5))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |shell, _, window, cx| {
                shell.activate_tab(id, window);
                cx.notify();
            }),
        )
        .child(
            div()
                .flex_shrink_0()
                .size(px(16.))
                .rounded(px(4.))
                .overflow_hidden()
                .child(match favicon {
                    Some(icon) => img(icon).size(px(16.)).into_any_element(),
                    None => {
                        chrome::icon(Icon::Tab, accent.opacity(if active { 0.85 } else { 0.5 }))
                            .into_any_element()
                    }
                }),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(tab.title.clone()),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(1.))
                .flex_shrink_0()
                .child(
                    row_action(
                        "pin",
                        id,
                        group.clone(),
                        Icon::Pin,
                        false,
                        shell.localization.text("pin-tab"),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |shell, _, _, cx| {
                            cx.stop_propagation();
                            shell.pin_tab(id);
                            cx.notify();
                        }),
                    ),
                )
                .child(
                    row_action(
                        "close",
                        id,
                        group,
                        Icon::Close,
                        active,
                        shell.localization.text("tab-close"),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |shell, _, window, cx| {
                            cx.stop_propagation();
                            shell.close_tab(id, window);
                            cx.notify();
                        }),
                    ),
                ),
        )
        .with_animation(
            ElementId::Name(format!("tab-selection-{id}-{active}").into()),
            Animation::new(duration).with_easing(ease_out_quadratic),
            move |row, progress| {
                if active {
                    row.bg(accent.opacity(0.07 + progress * 0.085))
                } else {
                    row
                }
            },
        )
}

fn row_action(
    action: &str,
    id: u64,
    group: SharedString,
    icon: Icon,
    visible: bool,
    label: String,
) -> Stateful<Div> {
    div()
        .id(ElementId::Name(format!("{action}-tab-{id}").into()))
        .size(px(21.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(5.))
        .when(!visible, |button| {
            button
                .opacity(0.)
                .group_hover(group, |style| style.opacity(1.))
        })
        .hover(|style| style.bg(rgba(chrome::PRESSED)))
        .tooltip(move |_, cx| cx.new(|_| Tooltip(label.clone())).into())
        .child(chrome::icon(icon, rgb(chrome::MUTED)))
}

fn ease_out_quadratic(progress: f32) -> f32 {
    1. - (1. - progress).powi(2)
}
