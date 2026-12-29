use super::{BrowserShell, BrowserTab, is_web_url, new_tab};
use crate::session_store::{MAX_ARCHIVED_TABS, MAX_RECENTLY_CLOSED_TABS, SavedClosedTab};
use gpui::Window;

#[derive(Clone, Copy)]
pub(super) enum TabRestore {
    RecentlyClosed(usize),
    Archived(usize),
}

impl BrowserShell {
    pub(crate) fn archive_active_tab(&mut self, window: &Window) {
        if self.is_private() {
            self.session_save_error = Some("private-no-archive");
            return;
        }
        let Some(tab) = self.tabs.iter().find(|tab| tab.id == self.active_tab) else {
            return;
        };
        if tab.pinned_url.is_some() {
            self.session_save_error = Some("tab-archive-unpin");
            return;
        }
        let Some(record) = self.closed_tab_record(tab) else {
            self.session_save_error = Some("tab-archive-page-required");
            return;
        };
        if self.archived_tabs.len() >= MAX_ARCHIVED_TABS {
            self.session_save_error = Some("tab-archive-full");
            return;
        }
        self.remove_tab(tab.id, window, Some(record));
    }

    pub(super) fn restore_archived_tab(&mut self, stable_id: &str, window: &Window) {
        if let Some(index) = self
            .archived_tabs
            .iter()
            .position(|tab| tab.id == stable_id)
        {
            self.open_tab(window, None, Some(TabRestore::Archived(index)));
        }
    }

    pub(crate) fn close_tab(&mut self, tab_id: u64, window: &Window) {
        self.remove_tab(tab_id, window, None);
    }

    fn remove_tab(&mut self, tab_id: u64, window: &Window, archived: Option<SavedClosedTab>) {
        self.dismiss_tab_switcher();
        let Some(index) = self.tabs.iter().position(|tab| tab.id == tab_id) else {
            return;
        };
        if self.tabs[index].pinned_url.is_some() {
            return;
        }
        let (replacement, next_tab_id) = if self.tabs.len() == 1 {
            let Some(next_tab_id) = self.next_tab_id.checked_add(1) else {
                crate::diagnostics::event("tab.close.id_exhausted");
                return;
            };
            (
                Some(self.new_tab_record(self.next_tab_id, None, None)),
                next_tab_id,
            )
        } else {
            (None, self.next_tab_id)
        };
        let was_active = tab_id == self.active_tab;
        let split_partner = self.split_view.and_then(|split| split.other(tab_id));
        let next_split = self.split_view.filter(|_| split_partner.is_none());
        let active_tab = if let Some(tab) = &replacement {
            tab.runtime_id
        } else if was_active && let Some(partner) = split_partner {
            partner
        } else if was_active {
            let next_index = if index + 1 < self.tabs.len() {
                index + 1
            } else {
                index - 1
            };
            self.tabs[next_index].id
        } else {
            self.active_tab
        };
        let recently_closed = archived
            .is_none()
            .then(|| self.closed_tab_record(&self.tabs[index]))
            .flatten()
            .map(|closed| {
                let mut tabs = self.recently_closed.clone();
                tabs.insert(0, closed);
                tabs.truncate(MAX_RECENTLY_CLOSED_TABS);
                tabs
            });
        self.session_save_error = None;
        if let Some(store) = &self.session_store {
            let mut session = self.saved_session();
            session.next_tab_id = next_tab_id;
            let space = session.active_space_mut();
            space.tabs.remove(index);
            space.tabs.extend(replacement.iter().cloned());
            space.active_tab_id = active_tab;
            space.split_view = next_split;
            if let Some(tabs) = &recently_closed {
                space.recently_closed.clone_from(tabs);
            }
            if let Some(tab) = &archived {
                space.archived_tabs.insert(0, tab.clone());
            }
            if let Err(error) = store.write_now(|store| store.save(session)) {
                self.session_save_error = Some(if archived.is_some() {
                    "tab-archive-save-failed"
                } else {
                    "tab-close-save-failed"
                });
                crate::diagnostics::event(&format!("tab.close.save_failed={error}"));
                return;
            }
        }

        if was_active {
            self.dismiss_peek();
        }
        if was_active || self.pending_tab_id == Some(tab_id) {
            self.pending_tab_id = None;
        }
        if was_active {
            self.navigation_core.borrow_mut().take();
        }
        let stable_id = self.tabs.remove(index).stable_id;
        let focus_replacement = (was_active && replacement.is_none()).then_some(active_tab);
        self.renderer
            .close_tab(tab_id, &self.space_id, &stable_id, focus_replacement);
        self.favicons.borrow_mut().remove(&tab_id);
        if let Some(tabs) = recently_closed {
            self.recently_closed = tabs;
        }
        if let Some(tab) = archived {
            self.archived_tabs.insert(0, tab);
        }
        if let Some(tab) = &replacement {
            self.tabs.push(BrowserTab::from(tab));
            self.next_tab_id = next_tab_id;
        }
        self.split_view = next_split;
        if split_partner.is_some() {
            self.split_drag_origin = None;
        }
        if was_active {
            self.active_tab = active_tab;
            *self.navigation_core.borrow_mut() = self
                .tabs
                .iter_mut()
                .find(|tab| tab.id == active_tab)
                .and_then(|tab| tab.session.take());
            self.show_active_tab();
            self.address_url = self.display_current_url();
            self.set_renderer_current_address();
            self.dismiss_address_editor();
            let needs_renderer = self.navigation_core.borrow().is_none();
            if needs_renderer {
                self.initialize_renderer(window);
            }
            if replacement.is_some() {
                self.focus_address();
            }
        } else if split_partner.is_some() {
            self.show_active_tab();
        }
        if split_partner.is_some() {
            self.sync_renderer_layout(window);
        }
    }

    pub(crate) fn close_empty_tab(&mut self, tab_id: u64, window: &Window) -> bool {
        if tab_id != self.active_tab
            || self.tabs.len() < 2
            || !self.navigation_state().is_some_and(|state| {
                !state.is_loading
                    && !state.can_go_back
                    && !state.can_go_forward
                    && state.url.as_deref().is_some_and(new_tab::is_new_tab_url)
            })
        {
            return false;
        }
        self.close_tab(tab_id, window);
        true
    }

    pub(crate) fn close_other_unpinned_tabs(&mut self) {
        self.dismiss_tab_switcher();
        let active_tab = self.active_tab;
        let keep_tab = |id, pinned| id == active_tab || pinned;
        let mut closing = self
            .tabs
            .iter()
            .filter(|tab| !keep_tab(tab.id, tab.pinned_url.is_some()))
            .peekable();
        if closing.peek().is_none() {
            return;
        }
        let recently_closed = closing
            .filter_map(|tab| self.closed_tab_record(tab))
            .chain(self.recently_closed.iter().cloned())
            .take(MAX_RECENTLY_CLOSED_TABS)
            .collect::<Vec<_>>();
        let next_split = self.split_view.filter(|split| {
            split.other(active_tab).is_some_and(|id| {
                self.tabs
                    .iter()
                    .any(|tab| tab.id == id && keep_tab(id, tab.pinned_url.is_some()))
            })
        });
        self.session_save_error = None;
        if let Some(store) = &self.session_store {
            let mut session = self.saved_session();
            let space = session.active_space_mut();
            space.split_view = next_split;
            space
                .tabs
                .retain(|tab| keep_tab(tab.runtime_id, tab.pinned_url.is_some()));
            space.recently_closed.clone_from(&recently_closed);
            if let Err(error) = store.write_now(|store| store.save(session)) {
                self.session_save_error = Some("tabs-close-save-failed");
                crate::diagnostics::event(&format!("tabs.close_others.save_failed={error}"));
                return;
            }
        }

        self.tabs.retain(|tab| {
            if keep_tab(tab.id, tab.pinned_url.is_some()) {
                return true;
            }
            self.renderer
                .close_tab(tab.id, &self.space_id, &tab.stable_id, None);
            self.favicons.borrow_mut().remove(&tab.id);
            false
        });
        self.pending_tab_id = self
            .pending_tab_id
            .filter(|id| self.tabs.iter().any(|tab| tab.id == *id));
        self.recently_closed = recently_closed;
        if self.split_view != next_split {
            self.split_view = next_split;
            self.split_drag_origin = None;
            self.show_active_tab();
        }
    }

    fn closed_tab_record(&self, tab: &BrowserTab) -> Option<SavedClosedTab> {
        if self.is_private() {
            return None;
        }
        self.page_url_for_tab(tab)
            .filter(|url| url.len() <= 8192 && is_web_url(url))
            .map(|url| SavedClosedTab {
                id: tab.stable_id.clone(),
                title: tab.title.clone(),
                url,
                group_id: tab.group_id.clone(),
            })
    }

    pub(crate) fn reopen_last_closed_tab(&mut self, window: &Window) {
        self.reopen_closed_tab(0, window);
    }

    pub(super) fn reopen_closed_tab(&mut self, index: usize, window: &Window) {
        self.open_tab(window, None, Some(TabRestore::RecentlyClosed(index)));
    }
}
