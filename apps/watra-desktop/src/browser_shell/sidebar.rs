use super::{BrowserShell, effective_sidebar_width, spaces};
use gpui::{prelude::*, *};

mod pinned;

pub(super) fn render(
    shell: &mut BrowserShell,
    window: &Window,
    cx: &mut Context<BrowserShell>,
) -> impl IntoElement {
    let sidebar_width = effective_sidebar_width(
        shell.sidebar_open,
        shell.sidebar_width,
        f32::from(window.viewport_size().width),
    );
    let new_tab_label = shell.localization.text("new-tab");
    let shell_entity = cx.entity();
    // The sidebar groups browser actions and the user's open tabs.
    div()
        .flex_1()
        .flex()
        .child(
            div()
                .w(px(sidebar_width))
                .h_full()
                .relative()
                .overflow_hidden()
                .bg(rgb(shell.appearance.theme.background()))
                .when(shell.sidebar_open, |sidebar| {
                    sidebar
                        .px_2()
                        .pt_1()
                        .pb_2()
                        .flex()
                        .flex_col()
                        .gap_1()
                        // Pinned shortcuts wrap as the sidebar changes width.
                        .child(pinned::render(shell, cx))
                        // This action creates a blank tab and opens address entry.
                        .child(
                            div()
                                .id("new-tab")
                                .h(px(32.))
                                .mt_2()
                                .px_2()
                                .flex()
                                .items_center()
                                .gap_2()
                                .rounded_md()
                                .cursor_pointer()
                                .hover(|style| style.bg(rgb(0x2b3037)))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, window, cx| {
                                        cx.stop_propagation();
                                        this.create_tab(window);
                                        cx.notify();
                                    }),
                                )
                                .child(
                                    div()
                                        .text_size(px(20.))
                                        .text_color(rgb(0x9da5b0))
                                        .child("+"),
                                )
                                .child(div().text_color(rgb(0xc4c8cf)).child(new_tab_label)),
                        )
                        // Regular tabs follow the pinned shortcuts without another heading.
                        .child(
                            div()
                                .id("tab-list")
                                .flex_1()
                                .overflow_y_scroll()
                                .text_size(px(13.))
                                .children(
                                    shell
                                        .tabs
                                        .iter()
                                        .filter(|tab| tab.pinned_url.is_none())
                                        .map(|tab| {
                                            let id = tab.id;
                                            let title = tab.title.clone();
                                            let active = id == shell.active_tab;
                                            let hovered = shell.hovered_tab == Some(id);
                                            let favicon = shell.favicons.borrow().get(&id).cloned();
                                            let has_favicon = favicon.is_some();
                                            div()
                                                .id(ElementId::Name(format!("tab-{id}").into()))
                                                .h(px(34.))
                                                .px_2()
                                                .flex()
                                                .items_center()
                                                .gap_2()
                                                .rounded_md()
                                                .when(active, |row| row.bg(rgb(0x343a43)))
                                                .when(!active, |row| {
                                                    row.hover(|style| style.bg(rgb(0x292d33)))
                                                })
                                                .cursor_pointer()
                                                .on_hover({
                                                    let shell_entity = shell_entity.clone();
                                                    move |is_hovered, _, cx| {
                                                        shell_entity.update(cx, |shell, cx| {
                                                            let next = if *is_hovered {
                                                                Some(id)
                                                            } else {
                                                                None
                                                            };
                                                            if shell.hovered_tab != next
                                                                && (*is_hovered
                                                                    || shell.hovered_tab
                                                                        == Some(id))
                                                            {
                                                                shell.hovered_tab = next;
                                                                cx.notify();
                                                            }
                                                        });
                                                    }
                                                })
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(move |this, _, window, cx| {
                                                        this.activate_tab(id, window);
                                                        cx.notify();
                                                    }),
                                                )
                                                // Show the page favicon, falling back to a neutral marker.
                                                .child(
                                                    div()
                                                        .size(px(16.))
                                                        .flex()
                                                        .items_center()
                                                        .justify_center()
                                                        .rounded(px(4.))
                                                        .overflow_hidden()
                                                        .when_some(favicon, |icon_box, icon| {
                                                            icon_box.child(img(icon).size(px(16.)))
                                                        })
                                                        .when(!has_favicon, |icon_box| {
                                                            icon_box
                                                                .text_size(px(12.))
                                                                .text_color(rgb(if active {
                                                                    0xe7a957
                                                                } else {
                                                                    0x9da5b0
                                                                }))
                                                                .child("◉")
                                                        }),
                                                )
                                                // Keep the tab name flexible while reserving space for close.
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .overflow_hidden()
                                                        .text_ellipsis()
                                                        .child(title),
                                                )
                                                .when(hovered, |row| {
                                                    row.child(
                                                        div()
                                                            .id(ElementId::Name(
                                                                format!("pin-tab-{id}").into(),
                                                            ))
                                                            .size(px(24.))
                                                            .flex()
                                                            .items_center()
                                                            .justify_center()
                                                            .rounded_sm()
                                                            .text_size(px(13.))
                                                            .text_color(rgb(0x9da5b0))
                                                            .hover(|style| style.bg(rgb(0x464c55)))
                                                            .tooltip({
                                                                let label = shell
                                                                    .localization
                                                                    .text("pin-tab");
                                                                move |_, cx| {
                                                                    cx.new(|_| {
                                                                        pinned::Tooltip(
                                                                            label.clone(),
                                                                        )
                                                                    })
                                                                    .into()
                                                                }
                                                            })
                                                            .on_mouse_down(
                                                                MouseButton::Left,
                                                                cx.listener(
                                                                    move |this, _, _, cx| {
                                                                        cx.stop_propagation();
                                                                        this.pin_tab(id);
                                                                        cx.notify();
                                                                    },
                                                                ),
                                                            )
                                                            .child("📌"),
                                                    )
                                                })
                                                // Each row owns its close action independently of selection.
                                                .when(hovered, |row| {
                                                    row.child(
                                                        div()
                                                            .id(ElementId::Name(
                                                                format!("close-tab-{id}").into(),
                                                            ))
                                                            .size(px(24.))
                                                            .flex()
                                                            .items_center()
                                                            .justify_center()
                                                            .rounded_sm()
                                                            .text_color(rgb(0x9da5b0))
                                                            .hover(|style| {
                                                                style
                                                                    .bg(rgb(0x464c55))
                                                                    .text_color(rgb(0xffffff))
                                                            })
                                                            .on_mouse_down(
                                                                MouseButton::Left,
                                                                cx.listener(
                                                                    move |this, _, window, cx| {
                                                                        cx.stop_propagation();
                                                                        this.close_tab(id, window);
                                                                        cx.notify();
                                                                    },
                                                                ),
                                                            )
                                                            .child("×"),
                                                    )
                                                })
                                        }),
                                ),
                        )
                        // Space switching remains visible while the tab list scrolls.
                        .child(spaces::dock(shell, sidebar_width, cx))
                        .when(shell.space_picker_open, |sidebar| {
                            sidebar.child(spaces::picker(shell, cx))
                        })
                }),
        )
        // The narrow divider is the draggable sidebar-width control.
        .when(shell.sidebar_open, |row| {
            row.child(
                div()
                    .id("sidebar-divider")
                    .w(px(1.))
                    .h_full()
                    .relative()
                    .child(
                        div()
                            .absolute()
                            .h(px(40.))
                            .top(relative(0.5))
                            .mt(px(-20.))
                            .rounded(px(2.))
                            .left(px(if shell.divider_hovered { -1. } else { 0. }))
                            .w(px(if shell.divider_hovered { 3. } else { 1. }))
                            .bg(if shell.divider_hovered || shell.resizing_sidebar {
                                rgba(0x707b8bcc)
                            } else {
                                rgba(0x00000000)
                            }),
                    )
                    .cursor(CursorStyle::ResizeLeftRight)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                            this.resize_offset = f32::from(event.position.x) - sidebar_width;
                            this.resizing_sidebar = true;
                            cx.notify();
                        }),
                    ),
            )
        })
        // CEF paints into the rounded content host beside the sidebar.
        .child(
            div().flex_1().h_full().p_2().child(
                div()
                    .size_full()
                    .rounded(px(8.))
                    .bg(rgb(shell.appearance.theme.background()))
                    .shadow_md(),
            ),
        )
}
