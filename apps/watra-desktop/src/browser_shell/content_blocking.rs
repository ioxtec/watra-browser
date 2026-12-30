use super::{
    BrowserShell,
    chrome::{self, Icon, Tooltip},
};
use crate::platform::macos::context_menu::{self, Entry};
use crate::{
    address_layout::HorizontalBounds,
    content_blocking::{RankedCounts, ResetScope, SiteExceptions, web_host},
    diagnostics,
};
use gpui::{prelude::*, *};
use url::Url;

impl BrowserShell {
    fn ad_block_host(&self) -> Option<String> {
        let url = Url::parse(&self.current_page_url()?).ok()?;
        web_host(&url).map(str::to_owned)
    }

    fn toggle_site_ad_blocking(&mut self, space_id: &str, host: &str) {
        if space_id != self.space_id || self.ad_block_host().as_deref() != Some(host) {
            return;
        }

        let mut exceptions = self.ad_block_exceptions.clone();
        if !exceptions.remove(host) {
            exceptions.insert(host.to_owned());
        }
        self.apply_exceptions(exceptions, true);
    }

    fn apply_exceptions(&mut self, exceptions: SiteExceptions, reload: bool) {
        if !self.is_private()
            && let Some(store) = &self.session_store
        {
            let mut session = self.saved_session();
            session.active_space_mut().ad_block_exceptions = exceptions.clone();
            if let Err(error) = store.write_now(|store| store.save(session)) {
                self.session_save_error = Some("ad-block-save-failed");
                diagnostics::event(&format!("ad_block.save_failed={error}"));
                return;
            }
        }

        if self.session_save_error == Some("ad-block-save-failed") {
            self.session_save_error = None;
        }
        self.renderer
            .set_ad_block_exceptions(&self.space_id, &exceptions);
        self.ad_block_exceptions = exceptions;
        if reload {
            self.reload_page();
        }
    }
}

pub(super) fn address_control(
    shell: &BrowserShell,
    bounds: HorizontalBounds,
    cx: &mut Context<BrowserShell>,
) -> Option<Stateful<Div>> {
    if shell.address_editing.get() || bounds.width < 54. {
        return None;
    }
    let host = shell.ad_block_host()?;
    let space_id = shell.space_id.clone();
    let allowed = shell.ad_block_exceptions.contains(&host);
    let label = shell.localization.text(if allowed {
        "ad-block-enable-site"
    } else {
        "ad-block-disable-site"
    });
    let label = format!("{label} · {}", shell.localization.text("ad-block-hint"));
    let palette = shell.toolbar_palette();
    let color = if allowed {
        palette.dim
    } else {
        shell.appearance.accent_text_on(palette.background)
    };
    Some(
        div()
            .id("ad-block-site")
            .flex()
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .size(px(24.))
            .rounded(px(6.))
            .hover(|style| style.bg(rgba(palette.hover)))
            .tooltip(move |_, cx| cx.new(|_| Tooltip(label.clone(), palette)).into())
            .on_mouse_down(MouseButton::Right, cx.listener(show_blocked_requests))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |shell, _, _, cx| {
                    cx.stop_propagation();
                    shell.toggle_site_ad_blocking(&space_id, &host);
                    cx.notify();
                }),
            )
            .child(chrome::icon(Icon::AdBlock { allowed }, rgb(color))),
    )
}

enum ShieldAction {
    Reset(ResetScope),
    Toggle,
    RemoveException(String),
}

fn exception_entries(exceptions: &SiteExceptions) -> Vec<Entry<ShieldAction>> {
    exceptions
        .iter()
        .map(|host| Entry::Action {
            title: host.clone(),
            checked: false,
            action: ShieldAction::RemoveException(host.clone()),
        })
        .collect()
}

fn count_entries(
    shell: &BrowserShell,
    counts: RankedCounts,
    label: &str,
    scope: ResetScope,
) -> Vec<Entry<ShieldAction>> {
    let total = counts
        .iter()
        .fold(0u64, |sum, (_, count)| sum.saturating_add(*count));
    let mut entries = vec![Entry::Disabled {
        title: format!(
            "{} · {label} · {total}",
            shell.localization.text("ad-block-summary")
        ),
    }];
    if counts.is_empty() {
        entries.push(Entry::Disabled {
            title: shell.localization.text("ad-block-empty"),
        });
    } else {
        entries.extend(counts.into_iter().map(|(host, count)| Entry::Disabled {
            title: format!("{host} × {count}"),
        }));
        entries.push(Entry::Action {
            title: shell.localization.text(match scope {
                ResetScope::Site => "ad-block-reset",
                ResetScope::Space => "ad-block-reset-space",
            }),
            checked: false,
            action: ShieldAction::Reset(scope),
        });
    }
    entries
}

fn show_blocked_requests(
    shell: &mut BrowserShell,
    event: &MouseDownEvent,
    window: &mut Window,
    cx: &mut Context<BrowserShell>,
) {
    cx.stop_propagation();
    let Some(site) = shell.ad_block_host() else {
        return;
    };
    let space = shell.space_id.clone();
    let summary = shell.renderer.blocked_requests(&space, &site);
    let mut entries = vec![Entry::Action {
        title: shell.localization.text("ad-block-toggle"),
        checked: !shell.ad_block_exceptions.contains(&site),
        action: ShieldAction::Toggle,
    }];
    entries.extend(count_entries(shell, summary.site, &site, ResetScope::Site));
    if !summary.space.is_empty() {
        let title = shell.localization.text("ad-block-space");
        entries.push(Entry::Submenu {
            entries: count_entries(shell, summary.space, &title, ResetScope::Space),
            title,
        });
    }
    if !shell.ad_block_exceptions.is_empty() {
        entries.push(Entry::Submenu {
            title: shell.localization.text("ad-block-remove-exception"),
            entries: exception_entries(&shell.ad_block_exceptions),
        });
    }
    let entity = cx.weak_entity();
    let mut app = cx.to_async();
    context_menu::show(window, event.position, entries, cx, move |action| {
        let _ = entity.update(&mut app, |shell, cx| {
            if shell.space_id == space && shell.ad_block_host().as_deref() == Some(&site) {
                match action {
                    ShieldAction::Reset(scope) => {
                        shell.renderer.reset_blocked_requests(&space, &site, scope)
                    }
                    ShieldAction::RemoveException(host) => {
                        let mut exceptions = shell.ad_block_exceptions.clone();
                        if exceptions.remove(&host) {
                            shell.apply_exceptions(exceptions, host == site);
                            cx.notify();
                        }
                    }
                    ShieldAction::Toggle => {
                        shell.toggle_site_ad_blocking(&space, &site);
                        cx.notify();
                    }
                }
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::{Entry, ShieldAction, SiteExceptions, exception_entries};

    #[test]
    fn exception_menu_pairs_sorted_titles_with_their_own_hosts() {
        let exceptions = SiteExceptions::from(["z.test".to_owned(), "a.test".to_owned()]);
        let entries = exception_entries(&exceptions);
        let mut hosts = Vec::new();
        for entry in entries {
            let Entry::Action {
                title,
                action: ShieldAction::RemoveException(host),
                ..
            } = entry
            else {
                panic!("Expected a removal action");
            };
            assert_eq!(title, host);
            hosts.push(host);
        }
        assert_eq!(hosts, ["a.test", "z.test"]);
        assert!(exception_entries(&SiteExceptions::new()).is_empty());
    }
}
