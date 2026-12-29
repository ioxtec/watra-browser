use super::*;
use crate::renderer_host::PermissionKind;

impl SettingsView {
    pub(super) fn permissions_content(
        &self,
        state: &BrowserSettingsState,
        cx: &mut Context<Self>,
    ) -> Div {
        let browser = self.browser_window;
        let mut panel = self
            .card("permissions-title", "permissions-detail")
            .child(self.value_row("permission-space", state.active_space_name.clone()));
        let Some(rows) = browser
            .read_with(cx, |shell, _| shell.site_permissions())
            .ok()
            .flatten()
        else {
            return panel.child(self.text("permissions-unavailable"));
        };
        if rows.is_empty() {
            return panel.child(self.text("permissions-empty"));
        }
        if self.permission_error.as_ref() == Some(&state.active_space_id) {
            panel = panel.child(
                div()
                    .text_color(rgb(self.palette.warning))
                    .child(self.text("permissions-failed")),
            );
        }
        for (index, row) in rows.into_iter().enumerate() {
            let space = state.active_space_id.clone();
            let kind = self.text(match row.kind {
                PermissionKind::Location => "permissions-location",
                PermissionKind::Notifications => "permissions-notifications",
            });
            let decision = self.text(if row.allowed {
                "permissions-allowed"
            } else {
                "permissions-blocked"
            });
            panel = panel.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .py_2()
                    .child(
                        div()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(div().truncate().child(row.origin.clone()))
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(rgb(self.palette.muted))
                                    .child(format!("{kind} · {decision}")),
                            ),
                    )
                    .child(
                        div()
                            .id(("reset-permission", index))
                            .flex_shrink_0()
                            .px_3()
                            .py_2()
                            .rounded_md()
                            .cursor_pointer()
                            .bg(rgb(self.palette.control))
                            .hover(|style| style.bg(rgb(self.palette.control_hover)))
                            .child(self.text("permissions-reset"))
                            .on_click(cx.listener(move |view, _, _, cx| {
                                let ok = browser
                                    .update(cx, |shell, _, _| shell.reset_permission(&space, &row))
                                    .unwrap_or(false);
                                view.permission_error = (!ok).then(|| space.clone());
                                cx.notify();
                            })),
                    ),
            );
        }
        panel
    }
}
