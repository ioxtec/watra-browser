// AppKit pointer tracking continues over the native CEF child view.
#![allow(unsafe_code)]

use super::{BrowserShell, address_display, maximum_sidebar_width};
use crate::{
    address_layout::{BAR_HEIGHT, BAR_TOP},
    diagnostics,
    platform::macos::{address_editor::reduce_motion, native_tab_switcher::NativeTabSwitcher},
    session_store::MIN_SIDEBAR_WIDTH,
};
use gpui::{App, Timer, WindowHandle, point, px};
use objc2_app_kit::{NSCursor, NSEvent, NSView};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{cell::Cell, rc::Rc, time::Duration};

pub(crate) fn spawn(
    cx: &mut App,
    browser_window: WindowHandle<BrowserShell>,
    quitting: Rc<Cell<bool>>,
) {
    cx.spawn(async move |cx| {
        let tab_switcher = browser_window
            .update(cx, |_, window, _| NativeTabSwitcher::attach(window))
            .ok()
            .flatten();
        let mut was_pressed = false;
        let mut next_motion_check = std::time::Instant::now();
        loop {
            Timer::after(Duration::from_millis(16)).await;
            if quitting.get() {
                break;
            }
            let focus_requested = browser_window.update(cx, |shell, window, cx| {
                if std::time::Instant::now() >= next_motion_check {
                    shell.reduce_motion = reduce_motion();
                    next_motion_check = std::time::Instant::now() + Duration::from_secs(1);
                }
                let mut redraw = false;
                if let Some(updater) = cx.try_global::<crate::platform::Updater>()
                    && shell.update_available != updater.available()
                {
                    shell.update_available = updater.available();
                    redraw = true;
                }
                let sidebar_progress = shell.sidebar_transition.value();
                let hover_progress = shell.address_hover.value();
                if shell.sidebar_progress != sidebar_progress
                    || shell.address_hover_progress != hover_progress
                {
                    shell.sidebar_progress = sidebar_progress;
                    shell.address_hover_progress = hover_progress;
                    redraw = true;
                }

                redraw |= shell.update_peek_events();
                if let Some(switcher) = &tab_switcher {
                    for action in switcher.drain() {
                        redraw |= shell.handle_switcher_key(action, window);
                    }
                }
                redraw |= shell.flush_address_action(window);
                redraw |= sync_page(shell, window);

                let favicon_revision = shell.favicon_revision.get();
                if shell.rendered_favicon_revision != favicon_revision {
                    shell.rendered_favicon_revision = favicon_revision;
                    redraw = true;
                }

                if let Ok(handle) = HasWindowHandle::window_handle(window)
                    && let RawWindowHandle::AppKit(handle) = handle.as_raw()
                {
                    let view = unsafe { &*handle.ns_view.as_ptr().cast::<NSView>() };
                    if let Some(native_window) = view.window() {
                        let buttons = NSEvent::pressedMouseButtons();
                        let left_pressed = buttons & 1 != 0;
                        let pressed = left_pressed && !was_pressed;
                        was_pressed = left_pressed;
                        if native_window.isKeyWindow() {
                            redraw |= shell.activate_focused_split_pane(window);
                            let mouse = native_window.mouseLocationOutsideOfEventStream();
                            let position = view.convertPoint_fromView(
                                objc2_foundation::NSPoint::new(mouse.x, mouse.y),
                                None,
                            );
                            let bounds = view.bounds();
                            let x = (position.x - bounds.origin.x) as f32;
                            let y = if view.isFlipped() {
                                (position.y - bounds.origin.y) as f32
                            } else {
                                (bounds.origin.y + bounds.size.height - position.y) as f32
                            };
                            shell.update_tab_hover(
                                native_window,
                                point(px(x), px(y)),
                                buttons != 0,
                            );
                            redraw |= track_pointer(
                                shell,
                                x,
                                y,
                                bounds.size.width as f32,
                                bounds.size.height as f32,
                                left_pressed,
                                pressed,
                            );
                        } else {
                            shell.tab_hover.clear();
                            redraw |= shell.track_split_resize(
                                0.,
                                f32::from(window.viewport_size().width),
                                false,
                            );
                            redraw |= shell.resizing_sidebar
                                || shell.divider_hovered
                                || shell.address_hovered;
                            shell.resizing_sidebar = false;
                            shell.divider_hovered = false;
                            if shell.address_hovered {
                                shell.set_address_hovered(false);
                            }
                            shell.address_focus_pending = false;
                            shell.address_editing.set(false);
                        }
                    }
                }

                if shell.rendered_address_editing != shell.address_editing.get() {
                    shell.rendered_address_editing = shell.address_editing.get();
                    shell.sync_renderer_layout(window);
                    redraw = true;
                }
                if redraw {
                    cx.notify();
                }
                if shell.address_focus_pending {
                    shell.address_focus_pending = false;
                    return true;
                }
                false
            });
            match focus_requested {
                Ok(true) => {
                    let _ = cx.update(|app| {
                        app.defer(move |app| {
                            let _ = browser_window.update(app, |shell, _, _| {
                                shell.focus_renderer_address();
                            });
                        });
                    });
                }
                Ok(false) => {}
                Err(_) => break,
            }
        }
    })
    .detach();
}

// Hidden recovery windows need the same renderer and navigation updates without input tracking.
pub(crate) fn sync_page(shell: &mut BrowserShell, window: &gpui::Window) -> bool {
    shell.initialize_renderer(window);
    let storage_changed = shell.update_space_storage_issue();
    update_page_chrome(shell) || storage_changed
}

fn update_page_chrome(shell: &mut BrowserShell) -> bool {
    let state = shell.navigation_state();
    let controls = state
        .as_ref()
        .map(|state| (state.can_go_back, state.can_go_forward, state.is_loading));
    let mut redraw = shell.navigation_controls != controls;
    shell.navigation_controls = controls;
    if let Some(raw) = state.and_then(|state| state.url) {
        let blank = address_display::is_blank(&raw);
        let new_tab = shell.localization.text("new-tab");
        let display_url = address_display::format(&raw, &new_tab);
        if shell.address_url != display_url {
            let title = if blank {
                new_tab
            } else {
                address_display::location_label(&raw)
            };
            shell.update_active_tab_location_title(&raw, title);
            shell.address_url = display_url;
            redraw = true;
        }
        let editor_url = if blank { "" } else { &raw };
        if shell.address_editor_url != editor_url {
            shell.set_renderer_address(editor_url);
            redraw = true;
        }
    }
    redraw
}

fn track_pointer(
    shell: &mut BrowserShell,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    left_pressed: bool,
    pressed: bool,
) -> bool {
    let sidebar_width = shell.visible_sidebar_width(width);
    let chrome = shell.chrome_layout(width, sidebar_width);
    let in_bar = !shell.focus_mode
        && (chrome.bar.left..=chrome.bar.right()).contains(&x)
        && (BAR_TOP..=BAR_TOP + BAR_HEIGHT).contains(&y);
    let mut redraw = shell.track_split_resize(x, width, left_pressed);
    if shell.address_editing.get() && pressed && !shell.address_focus_pending {
        let editor = chrome.editor(1., shell.renderer.address_extra_rows());
        let in_editor = (editor.horizontal.left..=editor.horizontal.right()).contains(&x)
            && (editor.top..=editor.top + editor.height).contains(&y);
        if !in_editor && !in_bar {
            diagnostics::event("address.editor.closed.outside_click");
            shell.address_editing.set(false);
            shell.address_focus_pending = false;
            redraw = true;
        }
    }
    let hover = !shell.address_editing.get()
        && !shell.focus_mode
        && (0.0..width).contains(&x)
        && (0.0..crate::address_layout::TOOLBAR_HEIGHT).contains(&y);
    if shell.address_hovered != hover {
        shell.set_address_hovered(hover);
        redraw = true;
    }
    if pressed && !shell.address_editing.get() && in_bar {
        shell.focus_address();
        redraw = true;
    }

    let was_resize_cursor = shell.divider_hovered || shell.resizing_sidebar;
    let hovered = !shell.focus_mode
        && shell.sidebar_open
        && shell.sidebar_progress == 1.
        && (shell.page_top()..height).contains(&y)
        && (x - sidebar_width).abs() <= 5.;
    if shell.divider_hovered != hovered {
        shell.divider_hovered = hovered;
        redraw = true;
    }
    if hovered || shell.resizing_sidebar {
        // Keep the fallback cursor available on macOS releases before columnResizeCursor.
        #[allow(deprecated)]
        NSCursor::resizeLeftRightCursor().set();
    } else if was_resize_cursor {
        NSCursor::arrowCursor().set();
    }
    if !shell.resizing_sidebar && pressed && hovered {
        shell.resizing_sidebar = true;
        shell.resize_offset = x - sidebar_width;
    }
    if shell.resizing_sidebar {
        if left_pressed {
            let width = (x - shell.resize_offset)
                .clamp(f32::from(MIN_SIDEBAR_WIDTH), maximum_sidebar_width(width));
            if shell.sidebar_width != width {
                shell.sidebar_width = width;
                redraw = true;
            }
        } else {
            shell.resizing_sidebar = false;
            redraw = true;
        }
    }
    redraw
}
