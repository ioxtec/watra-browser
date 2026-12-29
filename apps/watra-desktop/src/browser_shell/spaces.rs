use super::{
    BrowserShell,
    chrome::{self, Icon, Tooltip},
};
use crate::{
    platform::macos::text_prompt,
    session_store::valid_space_name,
    space_appearance::{SpaceIcon, SpaceTheme},
};
use gpui::{prelude::*, *};

/// Keep space navigation anchored below the tab list, as a compact icon dock.
pub(super) fn dock(
    shell: &BrowserShell,
    sidebar_width: f32,
    cx: &mut Context<BrowserShell>,
) -> impl IntoElement {
    let palette = shell.chrome();
    let spaces = shell
        .spaces()
        .into_iter()
        .map(|(id, name, appearance, active)| (id.to_owned(), name.to_owned(), appearance, active))
        .collect::<Vec<_>>();
    let can_add = spaces.len() < 20;
    let icons_fit = spaces.len() <= ((sidebar_width - 84.) / 36.).floor().max(1.) as usize;
    let new_space_label = shell.localization.text("new-space");
    div()
        .id("space-dock")
        .h(px(38.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap_1()
        .border_t_1()
        .border_color(rgba(palette.line))
        // Balance the add button so the space icons stay centered in the sidebar.
        .child(div().w(px(32.)).flex_shrink_0())
        .child(
            div()
                .id("space-dock-icons")
                .flex_1()
                .min_w(px(0.))
                .flex()
                .when(icons_fit, |icons| icons.justify_center())
                .gap_1()
                .overflow_x_scroll()
                .track_scroll(&shell.space_scroll)
                .children(spaces.into_iter().map(|(id, name, appearance, active)| {
                    let switch_id = id.clone();
                    div()
                        .id(ElementId::Name(format!("space-dock-{id}").into()))
                        .size(px(32.))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_md()
                        .cursor_pointer()
                        .text_size(px(18.))
                        .text_color(rgb(appearance.accent_text_on(shell.chrome_background())))
                        .when(active, |button| {
                            button.bg(chrome::tint(appearance.accent(), 0.14))
                        })
                        .when(!active, |button| {
                            button.hover(|style| style.bg(rgba(palette.hover)))
                        })
                        .tooltip(move |_, cx| cx.new(|_| Tooltip(name.clone(), palette)).into())
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |shell, _, window, cx| {
                                cx.stop_propagation();
                                shell.switch_space(&switch_id, window);
                                cx.notify();
                            }),
                        )
                        // A secondary click edits the selected space's appearance.
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |shell, _, window, cx| {
                                cx.stop_propagation();
                                shell.edit_space(&id, window);
                                cx.notify();
                            }),
                        )
                        .child(appearance.icon_glyph())
                })),
        )
        .when(can_add, |dock| {
            dock.child(
                div()
                    .id("add-space")
                    .size(px(32.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_md()
                    .cursor_pointer()
                    .text_size(px(21.))
                    .text_color(rgb(palette.muted))
                    .hover(|style| style.bg(rgba(palette.hover)))
                    .tooltip(move |_, cx| {
                        cx.new(|_| Tooltip(new_space_label.clone(), palette)).into()
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|shell, _, window, cx| {
                            cx.stop_propagation();
                            shell.create_space(window);
                            cx.notify();
                        }),
                    )
                    .child(chrome::icon(Icon::Add, rgb(palette.muted))),
            )
        })
        .when(!can_add, |dock| {
            dock.child(div().w(px(32.)).flex_shrink_0())
        })
}

/// The picker stays inside the sidebar so the native CEF child cannot cover it.
pub(super) fn picker(shell: &BrowserShell, cx: &mut Context<BrowserShell>) -> impl IntoElement {
    let palette = shell.chrome();
    let selected_icon = shell
        .appearance
        .custom_icon
        .is_none()
        .then_some(shell.appearance.icon);
    let selected_theme = shell
        .appearance
        .custom_background
        .is_none()
        .then_some(shell.appearance.theme);
    let heading = shell.localization.text("space-appearance");
    let icon_heading = shell.localization.text("space-icon");
    let color_heading = shell.localization.text("space-color");
    let close_label = shell.localization.text("close-space-confirm");
    let close_button_label = close_label.clone();
    let close_prompt = shell.localization.text("close-space-prompt");
    let close_cancel = shell.localization.text("space-cancel");
    let space_name = shell.space_name.clone();
    let space_id = shell.space_id.clone();
    let can_close = shell.can_close_space(&space_id);

    div()
        .id("space-appearance-picker")
        .absolute()
        .bottom(px(54.))
        .left(px(10.))
        .right(px(10.))
        .p_3()
        .rounded(px(13.))
        .border_1()
        .border_color(rgb(palette.border))
        .bg(shell.menu_background(palette.panel))
        .shadow_lg()
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(div().font_weight(FontWeight::MEDIUM).child(heading))
                .child(
                    div()
                        .id("close-space-picker")
                        .cursor_pointer()
                        .text_color(rgb(palette.muted))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|shell, _, _, cx| {
                                cx.stop_propagation();
                                shell.space_picker_open = false;
                                cx.notify();
                            }),
                        )
                        .child("×"),
                ),
        )
        .child(name_row(shell, cx))
        .child(
            div()
                .text_sm()
                .text_color(rgb(palette.muted))
                .child(icon_heading),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap_1()
                .children(SpaceIcon::ALL.into_iter().map(|icon| {
                    let space_id = space_id.clone();
                    div()
                        .id(ElementId::Name(format!("space-icon-{icon:?}").into()))
                        .size(px(36.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_md()
                        .cursor_pointer()
                        .text_size(px(19.))
                        .when(Some(icon) == selected_icon, |button| {
                            button.bg(rgb(palette.selected))
                        })
                        .hover(|style| style.bg(rgb(palette.control_hover)))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |shell, _, _, cx| {
                                cx.stop_propagation();
                                shell.set_space_icon(&space_id, icon);
                                cx.notify();
                            }),
                        )
                        .child(icon.glyph())
                })),
        )
        .child(
            div()
                .text_sm()
                .text_color(rgb(palette.muted))
                .child(color_heading),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap_2()
                .children(SpaceTheme::ALL.into_iter().map(|theme| {
                    let space_id = space_id.clone();
                    div()
                        .id(ElementId::Name(format!("space-color-{theme:?}").into()))
                        .size(px(27.))
                        .rounded_full()
                        .bg(rgb(theme.accent()))
                        .cursor_pointer()
                        .when(Some(theme) == selected_theme, |button| {
                            button.border_2().border_color(rgb(palette.text))
                        })
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |shell, _, _, cx| {
                                cx.stop_propagation();
                                shell.set_space_theme(&space_id, theme);
                                cx.notify();
                            }),
                        )
                })),
        )
        .when(can_close, |picker| {
            picker.child(
                div()
                    .id("close-current-space")
                    .mt_1()
                    .cursor_pointer()
                    .text_sm()
                    .text_color(rgb(palette.warning))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |_, _, window, cx| {
                            cx.stop_propagation();
                            let answer = window.prompt(
                                PromptLevel::Warning,
                                &close_prompt,
                                Some(&space_name),
                                &[
                                    PromptButton::ok(close_label.clone()),
                                    PromptButton::cancel(close_cancel.clone()),
                                ],
                                cx,
                            );
                            let id = space_id.clone();
                            window
                                .spawn(cx, async move |cx| {
                                    let response = answer.await.ok();
                                    // Native NSAlert responses start at 1000; other GPUI
                                    // platforms return the button's zero-based index.
                                    if matches!(response, Some(0 | 1000)) {
                                        let _ = cx.update_root(|view, window, app| {
                                            if let Ok(shell) = view.downcast::<BrowserShell>() {
                                                shell.update(app, |shell, cx| {
                                                    shell.close_space(&id, window);
                                                    shell.space_picker_open = false;
                                                    cx.notify();
                                                });
                                            }
                                        });
                                    }
                                })
                                .detach();
                        }),
                    )
                    .child(close_button_label),
            )
        })
}

fn name_row(shell: &BrowserShell, cx: &mut Context<BrowserShell>) -> impl IntoElement {
    let palette = shell.chrome();
    let space_id = shell.space_id.clone();
    div()
        .flex()
        .items_center()
        .gap_2()
        .text_sm()
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .text_ellipsis()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_color(rgb(palette.muted))
                .child(shell.space_name.clone()),
        )
        .child(
            div()
                .id("rename-space")
                .flex_shrink_0()
                .cursor_pointer()
                .text_color(rgb(shell.chrome_accent()))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |shell, _, window, cx| {
                        cx.stop_propagation();
                        shell.prompt_space_name(&space_id, window, cx);
                    }),
                )
                .child(shell.localization.text("space-rename")),
        )
}

impl BrowserShell {
    fn prompt_space_name(&self, id: &str, window: &Window, cx: &mut Context<Self>) {
        if id != self.space_id {
            return;
        }
        let space_id = id.to_owned();
        let async_window = window.to_async(cx);
        let executor = cx.foreground_executor().clone();
        text_prompt::show(
            window,
            &self.localization.text("space-rename-title"),
            &self.space_name,
            None,
            &self.localization.text("space-rename-save"),
            &self.localization.text("space-cancel"),
            move |name| {
                let mut window = async_window.clone();
                let space_id = space_id.clone();
                executor
                    .spawn(async move {
                        let _ = window.update_root(|view, _, app| {
                            if let Ok(shell) = view.downcast::<Self>() {
                                shell.update(app, |shell, cx| {
                                    shell.rename_space(&space_id, &name);
                                    cx.notify();
                                });
                            }
                        });
                    })
                    .detach();
            },
        );
    }

    fn rename_space(&mut self, id: &str, name: &str) {
        if id != self.space_id {
            return;
        }
        let name = name.trim();
        if !valid_space_name(name) {
            self.session_save_error = Some("space-name-invalid");
            return;
        }
        self.session_save_error = None;
        if name == self.space_name {
            return;
        }
        let previous = std::mem::replace(&mut self.space_name, name.to_owned());
        if let Some(store) = &self.session_store
            && let Err(error) = store.write_now(|store| store.save(self.saved_session()))
        {
            self.space_name = previous;
            self.session_save_error = Some("space-rename-save-failed");
            crate::diagnostics::event(&format!("space.rename.save_failed={error}"));
        }
    }
}
