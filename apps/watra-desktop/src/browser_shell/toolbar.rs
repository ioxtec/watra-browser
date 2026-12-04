use super::{
    BrowserShell, address_bar,
    chrome::{self, Icon, Tooltip},
};
use crate::{
    address_layout::{self, ChromeLayout},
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
        .on_mouse_down(MouseButton::Left, cx.listener(drag_toolbar))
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
            control(
                "exit-focus-mode",
                Icon::Focus,
                shell.localization.text("exit-focus-mode"),
                true,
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
