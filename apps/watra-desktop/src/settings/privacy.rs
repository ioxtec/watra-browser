use super::{BrowserSettingsState, SettingsView, appearance_button};
use crate::site_data::Request;
use gpui::{prelude::*, *};

const PAGE_SIZE: usize = 15;

#[derive(Clone, PartialEq)]
pub(super) enum Target {
    Site(String),
    Cache,
    Space,
}

#[derive(Default)]
pub(super) struct Privacy {
    pending: Option<(String, Target)>,
    page: usize,
}

impl SettingsView {
    fn request_clear(
        &self,
        space: &str,
        target: Target,
        label: &'static str,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let space = space.to_owned();
        let id = match &target {
            Target::Site(origin) => format!("clear-{origin}"),
            _ => label.to_owned(),
        };
        div()
            .id(ElementId::Name(id.into()))
            .rounded_md()
            .px_3()
            .py_2()
            .flex_shrink_0()
            .cursor_pointer()
            .text_sm()
            .bg(rgb(self.palette.control))
            .hover(|style| style.bg(rgb(self.palette.control_hover)))
            .child(self.text(label))
            .on_click(cx.listener(move |view, _, _, cx| {
                view.privacy.pending = Some((space.clone(), target.clone()));
                cx.notify();
            }))
    }

    fn confirmation(
        &self,
        state: &BrowserSettingsState,
        target: &Target,
        cx: &mut Context<Self>,
    ) -> Div {
        let (detail, confirm) = match target {
            Target::Site(_) => ("sites-site-warning", "sites-confirm"),
            Target::Space => ("sites-space-warning", "sites-schedule"),
            Target::Cache => ("sites-cache-warning", "sites-confirm"),
        };
        let space = state.active_space_id.clone();
        let target = target.clone();
        div()
            .flex()
            .flex_col()
            .gap_2()
            .rounded_md()
            .p_3()
            .bg(rgb(self.palette.panel))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(state.active_space_name.clone()),
            )
            .when_some(
                match &target {
                    Target::Site(site) => Some(site.clone()),
                    _ => None,
                },
                |view, site| view.child(site),
            )
            .child(div().text_sm().child(self.text(detail)))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .flex_wrap()
                    .child(
                        appearance_button(self.palette, "cancel-clear")
                            .child(self.text("space-cancel"))
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.privacy.pending = None;
                                cx.notify();
                            })),
                    )
                    .child(
                        appearance_button(self.palette, "confirm-clear")
                            .text_color(rgb(self.palette.warning))
                            .child(self.text(confirm))
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.privacy = Privacy::default();
                                let _ = view.browser_window.update(cx, |shell, _, cx| {
                                    match &target {
                                        Target::Site(site) => shell
                                            .start_site_task(&space, Request::Clear(site.clone())),
                                        Target::Cache => {
                                            shell.start_site_task(&space, Request::Cache)
                                        }
                                        Target::Space => shell.schedule_space_clear(&space, true),
                                    }
                                    cx.notify();
                                });
                                cx.notify();
                            })),
                    ),
            )
    }

    pub(super) fn privacy_content(
        &self,
        state: &BrowserSettingsState,
        cx: &mut Context<Self>,
    ) -> Div {
        let space = state.active_space_id.clone();
        let data = &state.site_data;
        let mut content = div()
            .flex()
            .flex_col()
            .gap_3()
            .child(self.value_row("settings-profile", state.active_space_name.clone()));
        let private = crate::session_store::is_private_space(&space);
        if private {
            content = content.child(self.card("private-space", "private-detail"));
        }
        if data.busy {
            return content.child(self.text("sites-busy"));
        }
        let pending = self
            .privacy
            .pending
            .as_ref()
            .filter(|(id, _)| id == &space)
            .map(|(_, target)| target);
        if let Some(target @ (Target::Space | Target::Cache)) = pending {
            return content.child(self.confirmation(state, target, cx));
        }
        if data.scheduled {
            let id = space.clone();
            content = content.child(
                self.card("sites-scheduled", "sites-scheduled-detail")
                    .child(
                        appearance_button(self.palette, "undo-clear")
                            .child(self.text("sites-undo"))
                            .on_click(cx.listener(move |view, _, _, cx| {
                                let _ = view.browser_window.update(cx, |shell, _, cx| {
                                    shell.schedule_space_clear(&id, false);
                                    cx.notify();
                                });
                            })),
                    ),
            );
        }
        let id = space.clone();
        let actions = div()
            .flex()
            .flex_wrap()
            .gap_2()
            .child(
                appearance_button(self.palette, "list-sites")
                    .child(self.text("sites-list"))
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.privacy = Privacy::default();
                        let _ = view.browser_window.update(cx, |shell, _, cx| {
                            shell.scan_sites(&id);
                            cx.notify();
                        });
                    })),
            )
            .child(self.request_clear(&space, Target::Cache, "sites-cache", cx))
            .when(!data.scheduled && data.persistent, |row| {
                row.child(self.request_clear(&space, Target::Space, "sites-space", cx))
            });
        let detail = if private {
            "private-sites"
        } else {
            "sites-detail"
        };
        content = content.child(self.card("sites-title", detail).child(actions));
        if let Some(key) = data.message {
            content = content.child(div().text_sm().child(self.text(key)));
        }
        let page = self
            .privacy
            .page
            .min(data.sites.len().saturating_sub(1) / PAGE_SIZE);
        for (site, info) in data.sites.iter().skip(page * PAGE_SIZE).take(PAGE_SIZE) {
            let target = Target::Site(site.clone());
            if pending == Some(&target) {
                content = content.child(self.confirmation(state, &target, cx));
                continue;
            }
            let mut labels = Vec::new();
            if info.cookies > 0 {
                labels.push(format!("{} · {}", self.text("sites-cookies"), info.cookies));
            }
            if info.offline {
                labels.push(self.text("sites-offline"));
            }
            if labels.is_empty() {
                labels.push(self.text("sites-recent"));
            }
            let detail = labels.join("   •   ");
            content = content.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .child(div().text_ellipsis().child(site.clone()))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(self.palette.muted))
                                    .child(detail),
                            ),
                    )
                    .child(self.request_clear(&space, target, "sites-remove", cx)),
            );
        }
        if data.sites.len() > PAGE_SIZE {
            let mut pages = div().flex().gap_2().items_center();
            for (key, next) in [
                ("sites-previous", page.saturating_sub(1)),
                ("sites-next", page + 1),
            ] {
                if next != page && next * PAGE_SIZE < data.sites.len() {
                    pages = pages.child(
                        appearance_button(self.palette, key)
                            .child(self.text(key))
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.privacy.page = next;
                                view.privacy.pending = None;
                                cx.notify();
                            })),
                    );
                }
            }
            content = content.child(pages);
        }
        let history = if private {
            "private-history"
        } else {
            "settings-history-detail"
        };
        content
            .child(self.card("settings-history", history))
            .child(self.card("settings-profile", "settings-profile-detail"))
    }
}
