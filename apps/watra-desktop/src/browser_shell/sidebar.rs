use super::{
    BrowserShell,
    chrome::{self, Icon, Tooltip},
    spaces,
};
use crate::{
    address_layout::{PAGE_INSET, PAGE_RADIUS, page_bounds},
    split_view::DIVIDER_WIDTH,
};
use gpui::{prelude::*, *};

use crate::platform::Updater;
use std::time::Duration;

mod active_tab;
mod archive;
pub(super) mod groups;
mod media;
pub(super) use media::MediaPanel;
mod pdf;
mod pinned;
mod reading;

pub(super) use groups::GroupMenu;

pub(super) use active_tab::TabListScroll;

pub(super) fn render(
    shell: &BrowserShell,
    sidebar_width: f32,
    viewport_width: f32,
    cx: &mut Context<BrowserShell>,
) -> impl IntoElement {
    let palette = shell.chrome();

    let full_width = shell.sidebar_full_width(viewport_width);
    let storage_issue = shell.space_storage_issue_name();
    let has_page = shell.navigation_core.borrow().is_some();
    let session_notice = shell.session_save_error.or(shell
        .session_checkpoint_failed
        .then_some("session-checkpoint-failed"));
    let space_notice = |name: &str| {
        storage_notice(
            palette,
            name.to_owned(),
            shell.localization.text("space-storage-unavailable"),
        )
    };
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
                            .when_some(session_notice, |sidebar, message| {
                                sidebar.child(
                                    div()
                                        .mx_2()
                                        .mb_2()
                                        .text_sm()
                                        .text_color(rgb(palette.muted))
                                        .child(shell.localization.text(message)),
                                )
                            })
                            .when(shell.session_store.is_none(), |sidebar| {
                                sidebar.child(
                                    storage_notice(
                                        palette,
                                        shell.localization.text("session-temporary"),
                                        shell.localization.text("session-temporary-explanation"),
                                    )
                                    .mx_1()
                                    .mb_2()
                                    .px_2()
                                    .py_2(),
                                )
                            })
                            .child(
                                div()
                                    .id("tab-list")
                                    .flex_1()
                                    .min_h(px(0.))
                                    .overflow_y_scroll()
                                    .track_scroll(&shell.tab_list_scroll.handle)
                                    .flex()
                                    .flex_col()
                                    .gap(px(if shell.roomy_tabs { 5. } else { 3. }))
                                    .children(pdf::render(shell, cx))
                                    .children(reading::render(shell))
                                    .when(!shell.top_tabs, |list| {
                                        list.children(pinned::render(shell, full_width - 20., cx))
                                            .children(groups::rows(shell, cx))
                                    })
                                    .children(archive::render(shell, cx)),
                            )
                            .children(media::render(shell, cx))
                            .children(
                                storage_issue
                                    .filter(|_| has_page)
                                    .map(|name| space_notice(name).mx_1().my_2().px_2().py_2()),
                            )
                            .when(!shell.top_tabs, |sidebar| {
                                sidebar.child(
                                    div()
                                        .flex_shrink_0()
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .child(new_tab(shell, false, cx).flex_1())
                                        .children(active_tab::button(shell, cx)),
                                )
                            })
                            .when(shell.update_available, |sidebar| {
                                sidebar.child(update_button(shell, cx))
                            })
                            .child(spaces::dock(shell, full_width, cx))
                            .when(!shell.top_tabs, |sidebar| {
                                sidebar.children(groups::menu(shell, cx))
                            })
                            .when(shell.space_picker_open, |sidebar| {
                                sidebar.child(spaces::picker(shell, cx))
                            }),
                    )
                })
                .when(
                    !shell.focus_mode && shell.sidebar_open && shell.sidebar_progress == 1.,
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
                                            .bg(chrome::tint(shell.appearance.accent(), 0.60)),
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
            super::tab_switcher::render(shell, cx)
                .map(IntoElement::into_any_element)
                .unwrap_or_else(|| {
                    super::peek::render(shell, cx)
                        .unwrap_or_else(|| {
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .h_full()
                                .px(px(PAGE_INSET))
                                .pb(px(PAGE_INSET))
                                .flex()
                                .map(|page| {
                                    if let Some(split) = shell.split_view {
                                        let (left, _) =
                                            split.panes(page_bounds(viewport_width, sidebar_width));
                                        page.child(
                                            page_surface(shell, split.left, cx).w(px(left.width)),
                                        )
                                        .child(split_divider(shell, cx))
                                        .child(
                                            page_surface(shell, split.right, cx).flex_1().min_w_0(),
                                        )
                                    } else {
                                        page.child(
                                            page_surface(shell, shell.active_tab, cx)
                                                .size_full()
                                                .children(storage_issue.filter(|_| !has_page).map(
                                                    |name| {
                                                        div()
                                                            .size_full()
                                                            .flex()
                                                            .items_center()
                                                            .justify_center()
                                                            .px_4()
                                                            .child(
                                                                space_notice(name)
                                                                    .max_w(px(360.))
                                                                    .px_4()
                                                                    .py_3(),
                                                            )
                                                    },
                                                )),
                                        )
                                    }
                                })
                        })
                        .into_any_element()
                }),
        )
}

fn page_surface(shell: &BrowserShell, tab_id: u64, cx: &mut Context<BrowserShell>) -> Div {
    let palette = shell.chrome();
    let joined = !shell.focus_mode
        && !shell.show_top_tabs()
        && !shell.show_bookmark_bar()
        && shell.split_view.is_none();
    div()
        .h_full()
        .relative()
        .child(
            div()
                .absolute()
                .inset(px(crate::address_layout::PAGE_FRAME))
                .rounded(px(PAGE_RADIUS - crate::address_layout::PAGE_FRAME))
                .bg(rgb(palette.background))
                .when(joined, |surface| {
                    surface
                        .top_0()
                        .rounded_t_none()
                        .bg(rgb(shell.toolbar_palette().background))
                }),
        )
        .when(
            shell
                .tabs
                .iter()
                .any(|tab| tab.id == tab_id && tab.renderer_stopped),
            |page| page.child(renderer_recovery(shell, tab_id, cx)),
        )
}

fn split_divider(shell: &BrowserShell, cx: &mut Context<BrowserShell>) -> impl IntoElement {
    let palette = shell.chrome();
    let accent = chrome::tint(shell.appearance.accent(), 0.5);
    let label = shell.localization.text("split-view-resize");
    div()
        .id("split-divider")
        .w(px(DIVIDER_WIDTH))
        .flex_shrink_0()
        .h_full()
        .flex()
        .items_center()
        .justify_center()
        .cursor(CursorStyle::ResizeLeftRight)
        .tooltip(move |_, cx| cx.new(|_| Tooltip(label.clone(), palette)).into())
        .child(div().w(px(2.)).h(px(32.)).rounded_full().bg(accent))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|shell, _, _, cx| {
                cx.stop_propagation();
                shell.begin_split_resize();
                cx.notify();
            }),
        )
}

fn renderer_recovery(
    shell: &BrowserShell,
    tab_id: u64,
    cx: &mut Context<BrowserShell>,
) -> impl IntoElement {
    let palette = shell.chrome();
    div()
        .size_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_3()
        .px_4()
        .child(shell.localization.text("page-renderer-stopped"))
        .child(
            div()
                .id(ElementId::Name(format!("recover-page-{tab_id}").into()))
                .rounded_md()
                .border_1()
                .border_color(rgba(palette.line))
                .bg(rgba(palette.hover))
                .hover(|style| style.bg(rgba(palette.pressed)))
                .cursor_pointer()
                .px_4()
                .py_2()
                .text_sm()
                .child(shell.localization.text("toolbar-reload"))
                .on_click(cx.listener(move |shell, _, window, _| {
                    if shell
                        .split_view
                        .is_some_and(|split| split.other(tab_id).is_some())
                    {
                        shell.activate_tab(tab_id, window);
                    }
                    if shell.active_tab == tab_id && shell.active_renderer_stopped() {
                        shell.reload_page();
                    }
                })),
        )
}

fn storage_notice(
    palette: crate::chrome_theme::ChromePalette,
    heading: String,
    description: String,
) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .rounded_md()
        .border_1()
        .border_color(rgba(palette.line))
        .bg(rgba(palette.hover))
        .text_sm()
        .child(heading)
        .child(div().text_color(rgb(palette.muted)).child(description))
}

fn space_header(shell: &BrowserShell, cx: &mut Context<BrowserShell>) -> impl IntoElement {
    let palette = shell.chrome();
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
        .hover(|style| style.bg(rgba(palette.hover)))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |shell, _, window, cx| {
                cx.stop_propagation();
                shell.tab_group_menu = None;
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
                .text_color(rgb(shell.chrome_accent()))
                .child(shell.appearance.icon_glyph()),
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
                .text_color(rgb(palette.muted))
                .child(shell.space_name.clone()),
        )
        .child(chrome::icon(Icon::Menu, rgb(palette.dim)))
}

fn unmute_button(
    shell: &BrowserShell,
    tab_id: u64,
    cx: &mut Context<BrowserShell>,
) -> Stateful<Div> {
    let palette = shell.chrome();
    let label = shell.localization.text("tab-unmute");
    div()
        .id(ElementId::Name(format!("unmute-tab-{tab_id}").into()))
        .size(px(22.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded_md()
        .cursor_pointer()
        .hover(|style| style.bg(rgba(palette.pressed)))
        .tooltip(move |_, cx| cx.new(|_| Tooltip(label.clone(), palette)).into())
        .child(chrome::icon(Icon::AudioMuted, rgb(palette.muted)))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |shell, _, _, cx| {
                cx.stop_propagation();
                if shell.set_tab_audio_muted(tab_id, false) {
                    cx.notify();
                }
            }),
        )
}

fn update_button(shell: &BrowserShell, cx: &App) -> impl IntoElement + use<> {
    let palette = shell.chrome();
    let hint = shell.localization.text("update-restart");
    let accent = shell.appearance.accent();
    div()
        .id("check-for-updates")
        .flex_shrink_0()
        .flex()
        .items_center()
        .h(px(32.))
        .px_2()
        .mb_1()
        .gap_2()
        .rounded(px(8.))
        .bg(chrome::tint(accent, 0.14))
        .text_color(rgb(palette.text))
        .text_size(px(12.5))
        .cursor_pointer()
        .hover(move |style| style.bg(chrome::tint(accent, 0.25)))
        .active(|style| style.bg(rgba(palette.pressed)))
        .tooltip(move |_, cx| cx.new(|_| Tooltip(hint.clone(), palette)).into())
        .relative()
        .child(
            canvas(
                |_, _, _| (),
                |bounds, _, window, cx| {
                    cx.global::<Updater>().position(window, bounds);
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
        )
        .child(chrome::icon(Icon::Reload, rgb(palette.text)))
        .child(
            div()
                .flex_1()
                .child(shell.localization.text("update-button")),
        )
        .child(
            div()
                .text_size(px(11.))
                .text_color(rgb(palette.muted))
                .child(
                    cx.global::<Updater>()
                        .available_version()
                        .unwrap_or_default(),
                ),
        )
}

pub(super) fn new_tab(
    shell: &BrowserShell,
    compact: bool,
    cx: &mut Context<BrowserShell>,
) -> Stateful<Div> {
    let palette = shell.chrome();
    let label = shell.localization.text("new-tab");
    let roomy = shell.roomy_tabs && !compact;
    div()
        .id("new-tab")
        .h(px(if roomy { 40. } else { 34. }))
        .mb(px(3.))
        .px(px(8.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap(px(8.))
        .rounded(px(8.))
        .cursor_pointer()
        .hover(|style| style.bg(rgba(palette.hover)).text_color(rgb(palette.text)))
        .active(|style| style.bg(rgba(palette.pressed)))
        .text_size(px(if shell.large_tab_labels { 15. } else { 12.5 }))
        .text_color(rgb(palette.muted))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|shell, _, window, cx| {
                cx.stop_propagation();
                shell.tab_group_menu = None;
                shell.create_tab(window);
                cx.notify();
            }),
        )
        .child(chrome::icon(Icon::Add, rgb(palette.muted)))
        .when(compact, |button| {
            button
                .w(px(34.))
                .justify_center()
                .mb(px(0.))
                .tooltip(move |_, cx| cx.new(|_| Tooltip(label.clone(), palette)).into())
        })
        .when(!compact, |button| {
            button
                .child(div().flex_1().child(shell.localization.text("new-tab")))
                .child(
                    div()
                        .text_size(px(10.))
                        .text_color(rgb(palette.dim))
                        .child("⌘T"),
                )
        })
}

pub(super) fn tab_row(
    shell: &BrowserShell,
    tab: &super::BrowserTab,
    width: Option<Pixels>,
    cx: &mut Context<BrowserShell>,
) -> impl IntoElement + use<> {
    let palette = shell.chrome();
    let id = tab.id;
    let group = SharedString::from(format!("tab-{id}"));
    let active = id == shell.active_tab;
    let pinned = tab.pinned_url.is_some();
    let media_button = media::toggle(shell, id, cx);
    let compact = media_button.is_some() && tab.audio_muted && !pinned;
    let accent = Hsla::from(rgb(shell.appearance.accent()));
    let icon_color = rgb(shell.chrome_accent());
    let favicon = shell.favicons.borrow().get(&id).cloned();
    let duration = Duration::from_millis(if shell.reduce_motion { 1 } else { 145 });

    let row = div()
        .id(ElementId::Name(group.clone()))
        .group(group.clone())
        .h(px(if shell.roomy_tabs && width.is_none() {
            40.
        } else {
            33.
        }))
        .when_some(width, |row, width| {
            row.w(if media_button.is_some() {
                width + px(23.)
            } else {
                width
            })
        })
        .px(px(if compact { 4. } else { 8. }))
        .flex_shrink_0()
        .relative()
        .flex()
        .items_center()
        .gap(px(if compact { 3. } else { 8. }))
        .rounded(px(8.))
        .cursor_pointer()
        .when(!active, |row| {
            row.hover(|style| style.bg(rgba(palette.hover)))
        })
        .text_color(rgb(if active { palette.text } else { palette.muted }))
        .text_size(px(if shell.large_tab_labels { 15. } else { 12.5 }))
        .on_click(cx.listener(move |shell, _, window, cx| {
            shell.tab_group_menu = None;
            shell.activate_tab(id, window);
            cx.notify();
        }))
        .when(!pinned, |row| {
            row.on_mouse_down(
                MouseButton::Right,
                cx.listener(move |shell, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    groups::open_menu(shell, GroupMenu::Tab(id), event.position, window, cx);
                }),
            )
        })
        .child(
            div()
                .flex_shrink_0()
                .size(px(16.))
                .rounded(px(4.))
                .overflow_hidden()
                .child(match favicon {
                    Some(icon) => img(icon).size(px(16.)).into_any_element(),
                    None => chrome::icon(Icon::Tab, icon_color).into_any_element(),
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
                .children(media_button)
                .when(tab.audio_muted, |actions| {
                    actions.child(unmute_button(shell, id, cx))
                })
                .when(!pinned, |actions| {
                    actions.child(
                        row_action(
                            palette,
                            "groups",
                            id,
                            group.clone(),
                            Icon::Menu,
                            false,
                            shell.localization.text("tab-group-options"),
                        )
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |shell, event: &MouseDownEvent, window, cx| {
                                cx.stop_propagation();
                                groups::open_menu(
                                    shell,
                                    GroupMenu::Tab(id),
                                    event.position,
                                    window,
                                    cx,
                                );
                            }),
                        ),
                    )
                })
                .when(!active, |actions| {
                    actions.child(
                        row_action(
                            palette,
                            "split",
                            id,
                            group.clone(),
                            Icon::Split,
                            shell
                                .split_view
                                .is_some_and(|split| split.other(id).is_some()),
                            shell.localization.text("split-view-with-tab"),
                        )
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |shell, _, window, cx| {
                                cx.stop_propagation();
                                shell.split_with(id, window);
                                cx.notify();
                            }),
                        ),
                    )
                })
                .child(
                    row_action(
                        palette,
                        "pin",
                        id,
                        group.clone(),
                        Icon::Pin,
                        pinned,
                        shell
                            .localization
                            .text(if pinned { "toggle-tab-pin" } else { "pin-tab" }),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |shell, _, _, cx| {
                            cx.stop_propagation();
                            if pinned {
                                shell.unpin_tab(id);
                            } else {
                                shell.pin_tab(id);
                            }
                            cx.notify();
                        }),
                    ),
                )
                .child(
                    row_action(
                        palette,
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
        .when(active && width.is_none(), |row| {
            row.child(shell.tab_list_scroll.measure_active_tab(id))
        });
    super::tab_hover::attach(row, shell, super::tab_hover::Target::Tab(id), cx)
        .when(!pinned, |row| groups::draggable_tab(row, shell, tab))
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
    palette: crate::chrome_theme::ChromePalette,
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
        .hover(|style| style.bg(rgba(palette.pressed)))
        .tooltip(move |_, cx| cx.new(|_| Tooltip(label.clone(), palette)).into())
        .child(chrome::icon(icon, rgb(palette.muted)))
}

fn ease_out_quadratic(progress: f32) -> f32 {
    1. - (1. - progress).powi(2)
}
