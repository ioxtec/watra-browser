use super::{BrowserShell, address_bar};
use crate::settings::SettingsView;
use gpui::{prelude::*, *};

#[derive(Clone, Copy)]
enum ToolbarIcon {
    Back,
    Forward,
    Reload,
    Menu,
}

fn toolbar_icon(icon: ToolbarIcon) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let mut path = PathBuilder::stroke(px(1.2));
            let p = |x: f32, y: f32| bounds.origin + point(px(x), px(y));
            match icon {
                ToolbarIcon::Back | ToolbarIcon::Forward => {
                    let x = |v| {
                        if matches!(icon, ToolbarIcon::Forward) {
                            16. - v
                        } else {
                            v
                        }
                    };
                    path.move_to(p(x(9.5), 3.));
                    path.line_to(p(x(4.5), 8.));
                    path.line_to(p(x(9.5), 13.));
                    path.move_to(p(x(4.5), 8.));
                    path.line_to(p(x(14.), 8.));
                }
                ToolbarIcon::Reload => {
                    for i in 0..=28 {
                        let angle = -0.65 + i as f32 / 28. * 5.3;
                        let point = p(8. + 5.5 * angle.cos(), 8. + 5.5 * angle.sin());
                        if i == 0 {
                            path.move_to(point);
                        } else {
                            path.line_to(point);
                        }
                    }
                    path.move_to(p(12.4, 1.5));
                    path.line_to(p(12.4, 5.5));
                    path.line_to(p(8.4, 5.5));
                }
                ToolbarIcon::Menu => {
                    for x in [3., 8., 13.] {
                        path.move_to(p(x, 7.));
                        path.line_to(p(x, 9.));
                    }
                }
            }
            if let Ok(path) = path.build() {
                window.paint_path(path, rgb(0xb8bec8));
            }
        },
    )
    .size(px(16.))
}

pub(super) fn render(
    shell: &mut BrowserShell,
    window: &Window,
    cx: &mut Context<BrowserShell>,
) -> impl IntoElement {
    let settings_title = shell.localization.text("settings-title");
    div()
        // Native buttons and toolbar share a center at 27 points.
        .h(px(54.))
        .relative()
        .pt(px(13.))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|shell, event: &MouseDownEvent, window, cx| {
                let x = f32::from(event.position.x);
                let y = f32::from(event.position.y);
                if !shell.can_start_window_drag(x, y, f32::from(window.viewport_size().width)) {
                    return;
                }
                if event.click_count == 2 {
                    window.zoom_window();
                } else {
                    shell.begin_window_drag(window, cx);
                }
            }),
        )
        .pl(px(100.))
        .pr_4()
        .flex()
        .items_start()
        .gap_2()
        // Sidebar toggle control.
        .child(
            div()
                .id("toggle-sidebar")
                .w(px(28.))
                .h(px(28.))
                .flex()
                .items_center()
                .justify_center()
                .rounded_md()
                .cursor_pointer()
                .hover(|style| style.bg(rgb(0x363b42)))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        crate::diagnostics::event("address.click");
                        cx.stop_propagation();
                        this.sidebar_open = !this.sidebar_open;
                        cx.notify();
                    }),
                )
                .child(
                    div()
                        .w(px(15.))
                        .h(px(12.))
                        .border_1()
                        .border_color(rgb(0xb8bec8))
                        .rounded(px(2.))
                        .child(
                            div()
                                .w(px(5.))
                                .h_full()
                                .border_r_1()
                                .border_color(rgb(0xb8bec8)),
                        ),
                ),
        )
        // Back navigation control.
        .child(
            div()
                .id("back")
                .size(px(28.))
                .text_size(px(26.))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.go_back();
                    }),
                )
                .child(toolbar_icon(ToolbarIcon::Back)),
        )
        // Forward navigation control.
        .child(
            div()
                .id("forward")
                .size(px(28.))
                .text_size(px(26.))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.go_forward();
                    }),
                )
                .child(toolbar_icon(ToolbarIcon::Forward)),
        )
        // Reload the current page.
        .child(
            div()
                .id("reload")
                .size(px(28.))
                .text_size(px(22.))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.reload();
                    }),
                )
                .child(toolbar_icon(ToolbarIcon::Reload)),
        )
        .child(address_bar::render(shell, window, cx))
        // Toolbar menu entry point for settings.
        .child(
            div()
                .id("settings-menu")
                .absolute()
                .right(px(16.))
                .top(px(13.))
                .size(px(28.))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .rounded_md()
                .hover(|style| style.bg(rgb(0x363b42)))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |shell, _, window, cx| {
                        cx.stop_propagation();
                        if let Some(existing) = shell.settings_window
                            && existing
                                .update(cx, |_, window, _| window.activate_window())
                                .is_ok()
                        {
                            return;
                        }
                        let Some(browser_window) =
                            window.window_handle().downcast::<BrowserShell>()
                        else {
                            return;
                        };
                        let window_title = settings_title.clone();
                        // Wait until the toolbar releases its borrow of the browser shell.
                        cx.defer(move |cx| {
                            let bounds = Bounds::centered(None, size(px(820.), px(620.)), cx);
                            let opened = cx.open_window(
                                WindowOptions {
                                    titlebar: Some(TitlebarOptions {
                                        title: Some(window_title.into()),
                                        ..Default::default()
                                    }),
                                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                                    window_min_size: Some(size(px(680.), px(480.))),
                                    ..Default::default()
                                },
                                move |_, cx| cx.new(|cx| SettingsView::new(browser_window, cx)),
                            );
                            if let Ok(handle) = opened {
                                let _ = browser_window.update(cx, |shell, _, _| {
                                    shell.settings_window = Some(handle);
                                });
                            }
                        });
                    }),
                )
                .child(toolbar_icon(ToolbarIcon::Menu)),
        )
}
