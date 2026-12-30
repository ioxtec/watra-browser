use super::{
    BrowserShell, address_bar,
    chrome::{self, Icon, Tooltip},
};
use crate::{
    address_layout::{self, ChromeLayout},
    platform::macos::{
        application::{CheckForUpdates, OpenAbout, Quit},
        context_menu,
    },
    renderer_host::TerminalPresentation,
    settings,
};
use gpui::{prelude::*, *};

pub(super) fn render(
    shell: &mut BrowserShell,
    layout: ChromeLayout,
    sidebar_width: f32,
    cx: &mut Context<BrowserShell>,
) -> impl IntoElement {
    let palette = shell.toolbar_palette();
    let inset = address_layout::PAGE_INSET + address_layout::PAGE_FRAME;
    let toolbar_layout = shell.toolbar_layout();
    let (can_go_back, can_go_forward, is_loading) = shell.navigation_controls.unwrap_or_default();
    let (reload_icon, reload_label) = if is_loading {
        (Icon::Close, "toolbar-stop")
    } else {
        (Icon::Reload, "toolbar-reload")
    };
    let toggle = if shell.sidebar_open {
        "sidebar-hide"
    } else {
        "sidebar-show"
    };
    div()
        .id("page-toolbar")
        // AppKit tracking also clears this state when the pointer enters the native page.
        .on_hover(cx.listener(|shell, over: &bool, _, cx| {
            let hovered = *over && !shell.address_editing.get();
            if hovered != shell.address_hovered {
                shell.set_address_hovered(hovered);
                cx.notify();
            }
        }))
        .h(px(address_layout::TOOLBAR_HEIGHT))
        .flex_shrink_0()
        .relative()
        .on_mouse_down(MouseButton::Left, cx.listener(drag_toolbar))
        .child(
            div()
                .absolute()
                .left(px(sidebar_width + inset))
                .right(px(inset))
                .top(px(address_layout::TOOLBAR_INSET))
                .bottom_0()
                .rounded_t(px(address_layout::PAGE_RADIUS - address_layout::PAGE_FRAME))
                .bg(rgb(palette.background))
                .border_b_1()
                .border_color(chrome::tint(palette.overlay, 0.055)),
        )
        .child(
            checkpoint_control(
                "toggle-sidebar",
                Icon::Sidebar,
                toggle,
                shell,
                !shell.sidebar_open && shell.session_checkpoint_failed,
            )
            .absolute()
            .left(px(address_layout::TOGGLE_LEFT))
            .top(px(address_layout::BAR_TOP))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|shell, _, _, cx| {
                    cx.stop_propagation();
                    shell.set_sidebar_open(!shell.sidebar_open);
                    cx.notify();
                }),
            ),
        )
        .when_some(layout.navigation_left, |toolbar, left| {
            toolbar.child(
                div()
                    .absolute()
                    .left(px(left))
                    .top(px(address_layout::BAR_TOP))
                    .flex()
                    .gap(px(address_layout::CONTROL_GAP))
                    .when(!toolbar_layout.hide_back, |group| {
                        group.child(navigation(
                            "back",
                            Icon::Back,
                            "toolbar-back",
                            can_go_back,
                            BrowserShell::go_back,
                            shell,
                            cx,
                        ))
                    })
                    .when(!toolbar_layout.hide_forward, |group| {
                        group.child(navigation(
                            "forward",
                            Icon::Forward,
                            "toolbar-forward",
                            can_go_forward,
                            BrowserShell::go_forward,
                            shell,
                            cx,
                        ))
                    })
                    .when(!toolbar_layout.hide_reload, |group| {
                        group.child(navigation(
                            "reload",
                            reload_icon,
                            reload_label,
                            shell.navigation_controls.is_some(),
                            BrowserShell::reload,
                            shell,
                            cx,
                        ))
                    }),
            )
        })
        .child(address_bar::render(shell, layout.bar, cx))
        .when_some(layout.space_switcher_left, |toolbar, left| {
            toolbar.child(space_switcher(shell, left, cx))
        })
        .when_some(layout.terminal_left, |toolbar, left| {
            toolbar.child(terminal_control(shell, left, cx))
        })
        .child(
            control(
                shell.toolbar_palette(),
                "settings",
                Icon::Settings,
                shell.localization.text("toolbar-settings"),
                true,
            )
            .absolute()
            .left(px(layout.settings_left))
            .top(px(address_layout::BAR_TOP))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _, window, cx| {
                    cx.stop_propagation();
                    if let Some(browser_window) = window.window_handle().downcast::<BrowserShell>()
                    {
                        cx.defer(move |cx| settings::open(browser_window, cx));
                    }
                }),
            ),
        )
        .child(
            control(
                palette,
                "quick-actions",
                Icon::Menu,
                shell.localization.text("toolbar-actions"),
                true,
            )
            .absolute()
            .left(px(layout.menu_left))
            .top(px(address_layout::BAR_TOP))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |shell, _, window, cx| {
                    cx.stop_propagation();
                    quick_actions(shell, layout.menu_left, window, cx);
                }),
            ),
        )
}

fn quick_actions(shell: &BrowserShell, left: f32, window: &Window, cx: &mut App) {
    let entry = |key, action: Box<dyn Action>| context_menu::Entry::Action {
        title: shell.localization.text(key),
        checked: false,
        action,
    };
    let mut entries = vec![entry("menu-about", Box::new(OpenAbout))];
    if cx.has_global::<crate::platform::Updater>() {
        entries.push(entry("menu-updates", Box::new(CheckForUpdates)));
    }
    entries.push(entry("menu-quit", Box::new(Quit)));
    let anchor = point(
        px(left),
        px(address_layout::BAR_TOP + address_layout::CONTROL_SIZE),
    );
    let app = cx.to_async();
    context_menu::show(window, anchor, entries, cx, move |action| {
        let _ = app.update(|cx| cx.dispatch_action(action.as_ref()));
    });
}

fn terminal_control(
    shell: &BrowserShell,
    left: f32,
    cx: &mut Context<BrowserShell>,
) -> Stateful<Div> {
    control(
        shell.toolbar_palette(),
        "terminal-menu",
        Icon::Terminal,
        shell.localization.text("menu-terminal-view"),
        true,
    )
    .absolute()
    .left(px(left))
    .top(px(address_layout::BAR_TOP))
    .on_mouse_down(
        MouseButton::Left,
        cx.listener(move |shell, _, window, cx| {
            cx.stop_propagation();
            let Some(browser_window) = window.window_handle().downcast::<BrowserShell>() else {
                return;
            };
            let tab_id = shell.active_tab;
            let current = shell.renderer.terminal_view(tab_id);
            let choices = [
                (
                    TerminalPresentation::Ascii,
                    shell.localization.text("menu-terminal-view"),
                ),
                (
                    TerminalPresentation::Text,
                    shell.localization.text("toolbar-terminal-text"),
                ),
                (
                    TerminalPresentation::Page,
                    shell.localization.text("toolbar-terminal-exit"),
                ),
            ];
            let entries = choices
                .into_iter()
                .map(|(action, title)| {
                    if let Some(current) = current {
                        context_menu::Entry::Action {
                            title,
                            checked: current == action,
                            action,
                        }
                    } else {
                        context_menu::Entry::Disabled { title }
                    }
                })
                .collect();
            let anchor = point(
                px(left),
                px(address_layout::BAR_TOP + address_layout::CONTROL_SIZE),
            );
            let mut app = cx.to_async();
            context_menu::show(window, anchor, entries, cx, move |mode| {
                let _ = browser_window.update(&mut app, |shell, _, _| {
                    if shell.active_tab == tab_id {
                        shell.renderer.set_terminal_view(tab_id, mode);
                    }
                });
            });
        }),
    )
}

fn drag_toolbar(
    shell: &mut BrowserShell,
    event: &MouseDownEvent,
    window: &mut Window,
    cx: &mut Context<BrowserShell>,
) {
    // Leave AppKit's traffic lights and the window-resize edge alone.
    if event.position.x < px(82.) || event.position.y < px(6.) {
        return;
    }
    if event.click_count == 2 {
        window.zoom_window();
    } else {
        shell.begin_window_drag(window, cx);
    }
}

fn space_switcher(
    shell: &BrowserShell,
    left: f32,
    cx: &mut Context<BrowserShell>,
) -> impl IntoElement {
    let palette = shell.toolbar_palette();
    let active_name = shell.active_space_name().to_owned();
    let appearance = shell.appearance;
    div()
        .absolute()
        .left(px(left))
        .top(px(address_layout::BAR_TOP))
        .w(px(address_layout::SPACE_SWITCHER_WIDTH))
        .h(px(address_layout::CONTROL_SIZE))
        .flex()
        .items_center()
        .rounded(px(8.))
        .bg(rgba(palette.hover))
        .child(space_arrow(
            palette,
            "toolbar-previous-space",
            Icon::ChevronLeft,
            shell.localization.text("space-previous"),
            -1,
            cx,
        ))
        .child(
            div()
                .id("toolbar-current-space")
                .size(px(address_layout::CONTROL_SIZE))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(17.))
                .text_color(rgb(shell.appearance.accent_text_on(palette.background)))
                .tooltip(move |_, cx| cx.new(|_| Tooltip(active_name.clone(), palette)).into())
                .child(appearance.icon_glyph()),
        )
        .child(space_arrow(
            palette,
            "toolbar-next-space",
            Icon::ChevronRight,
            shell.localization.text("space-next"),
            1,
            cx,
        ))
}

fn space_arrow(
    palette: crate::chrome_theme::ChromePalette,
    id: &'static str,
    icon: Icon,
    label: String,
    direction: isize,
    cx: &mut Context<BrowserShell>,
) -> Stateful<Div> {
    control(palette, id, icon, label, true)
        .w(px(address_layout::SPACE_SWITCHER_ARROW_WIDTH))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |shell, _, window, cx| {
                cx.stop_propagation();
                shell.switch_space_relative(direction, window);
                cx.notify();
            }),
        )
}

fn control(
    palette: crate::chrome_theme::ChromePalette,
    id: &'static str,
    icon: Icon,
    label: String,
    enabled: bool,
) -> Stateful<Div> {
    div()
        .id(id)
        .size(px(address_layout::CONTROL_SIZE))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(8.))
        .when(enabled, |button| {
            button
                .cursor_pointer()
                .hover(|style| style.bg(rgba(palette.hover)))
                .active(|style| style.bg(rgba(palette.pressed)))
        })
        .tooltip(move |_, cx| cx.new(|_| Tooltip(label.clone(), palette)).into())
        .child(chrome::icon(
            icon,
            chrome::tint(palette.muted, if enabled { 1. } else { 0.35 }),
        ))
}

fn checkpoint_control(
    id: &'static str,
    icon: Icon,
    label: &str,
    shell: &BrowserShell,
    show_warning: bool,
) -> Stateful<Div> {
    let mut label = shell.localization.text(label);
    if show_warning {
        label.push('\n');
        label.push_str(&shell.localization.text("session-checkpoint-failed"));
    }
    control(
        if shell.focus_mode || shell.sidebar_progress > 0.4 {
            shell.chrome()
        } else {
            shell.toolbar_palette()
        },
        id,
        icon,
        label,
        true,
    )
    .when(show_warning, |button| {
        button.child(
            div()
                .absolute()
                .top(px(4.))
                .right(px(4.))
                .size(px(7.))
                .rounded_full()
                .bg(rgb(0xf0b95a)),
        )
    })
}

pub(super) fn render_focus(
    shell: &BrowserShell,
    cx: &mut Context<BrowserShell>,
) -> impl IntoElement {
    div()
        .h(px(address_layout::TOOLBAR_HEIGHT))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_end()
        .gap_1()
        .px(px(16.))
        .on_mouse_down(MouseButton::Left, cx.listener(drag_toolbar))
        .child(
            control(
                shell.chrome(),
                "focus-address",
                Icon::Search,
                shell.localization.text("address-menu-open"),
                true,
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|shell, _, _, cx| {
                    cx.stop_propagation();
                    shell.focus_address();
                    cx.notify();
                }),
            ),
        )
        .child(
            checkpoint_control(
                "exit-focus-mode",
                Icon::Focus,
                "exit-focus-mode",
                shell,
                shell.session_checkpoint_failed,
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|shell, _, window, cx| {
                    cx.stop_propagation();
                    shell.toggle_focus_mode(window);
                    cx.notify();
                }),
            ),
        )
}

fn navigation(
    id: &'static str,
    icon: Icon,
    label: &str,
    enabled: bool,
    action: fn(&mut BrowserShell),
    shell: &BrowserShell,
    cx: &mut Context<BrowserShell>,
) -> Stateful<Div> {
    control(
        shell.toolbar_palette(),
        id,
        icon,
        shell.localization.text(label),
        enabled,
    )
    .on_mouse_down(
        MouseButton::Left,
        cx.listener(move |shell, _, _, cx| {
            cx.stop_propagation();
            if enabled {
                action(shell);
            }
        }),
    )
}
