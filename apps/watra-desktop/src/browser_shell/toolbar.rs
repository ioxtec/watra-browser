use super::{
    BrowserShell, address_bar,
    chrome::{self, Icon, Tooltip},
};
use crate::{
    address_layout::{self, ChromeLayout},
    platform::macos::terminal_menu,
    renderer_host::TerminalPresentation,
    settings,
};
use gpui::{prelude::*, *};

pub(super) fn render(
    shell: &mut BrowserShell,
    layout: ChromeLayout,
    cx: &mut Context<BrowserShell>,
) -> impl IntoElement {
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
        .h(px(address_layout::TOOLBAR_HEIGHT))
        .flex_shrink_0()
        .relative()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|shell, event: &MouseDownEvent, window, cx| {
                // Leave AppKit's traffic lights and the window-resize edge alone.
                if event.position.x < px(82.) || event.position.y < px(6.) {
                    return;
                }
                if event.click_count == 2 {
                    window.zoom_window();
                } else {
                    shell.begin_window_drag(window, cx);
                }
            }),
        )
        .child(
            control(
                "toggle-sidebar",
                Icon::Sidebar,
                shell.localization.text(toggle),
                true,
            )
            .absolute()
            .left(px(address_layout::TOGGLE_LEFT))
            .top(px(address_layout::BAR_TOP))
            .when(shell.sidebar_open, |button| button.bg(rgba(chrome::HOVER)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|shell, _, _, cx| {
                    cx.stop_propagation();
                    shell.set_sidebar_open(!shell.sidebar_open);
                    cx.notify();
                }),
            ),
        )
        .child(
            div()
                .absolute()
                .left(px(layout.navigation_left))
                .top(px(address_layout::BAR_TOP))
                .flex()
                .gap(px(address_layout::CONTROL_GAP))
                .child(navigation(
                    "back",
                    Icon::Back,
                    "toolbar-back",
                    can_go_back,
                    BrowserShell::go_back,
                    shell,
                    cx,
                ))
                .child(navigation(
                    "forward",
                    Icon::Forward,
                    "toolbar-forward",
                    can_go_forward,
                    BrowserShell::go_forward,
                    shell,
                    cx,
                ))
                .child(navigation(
                    "reload",
                    reload_icon,
                    reload_label,
                    shell.navigation_controls.is_some(),
                    BrowserShell::reload,
                    shell,
                    cx,
                )),
        )
        .child(address_bar::render(shell, layout.bar, cx))
        .child(
            control(
                "terminal-menu",
                Icon::Terminal,
                shell.localization.text("menu-terminal-view"),
                true,
            )
            .absolute()
            .left(px(layout.terminal_left))
            .top(px(address_layout::BAR_TOP))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |shell, _, window, cx| {
                    cx.stop_propagation();
                    let Some(browser_window) = window.window_handle().downcast::<BrowserShell>()
                    else {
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
                    terminal_menu::show(
                        window,
                        cx,
                        layout.terminal_left,
                        current,
                        choices,
                        move |mode, cx| {
                            let _ = browser_window.update(cx, |shell, _, _| {
                                if shell.active_tab == tab_id {
                                    shell.renderer.set_terminal_view(tab_id, mode);
                                }
                            });
                        },
                    );
                }),
            ),
        )
        .child(
            control(
                "settings-menu",
                Icon::Menu,
                shell.localization.text("toolbar-settings"),
                true,
            )
            .absolute()
            .left(px(layout.menu_left))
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
}

fn control(id: &'static str, icon: Icon, label: String, enabled: bool) -> Stateful<Div> {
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
                .hover(|style| style.bg(rgba(chrome::HOVER)))
                .active(|style| style.bg(rgba(chrome::PRESSED)))
        })
        .tooltip(move |_, cx| cx.new(|_| Tooltip(label.clone())).into())
        .child(chrome::icon(
            icon,
            chrome::tint(chrome::MUTED, if enabled { 1. } else { 0.35 }),
        ))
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
    control(id, icon, shell.localization.text(label), enabled).on_mouse_down(
        MouseButton::Left,
        cx.listener(move |shell, _, _, cx| {
            cx.stop_propagation();
            if enabled {
                action(shell);
            }
        }),
    )
}
