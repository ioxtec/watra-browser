use super::{BrowserShell, is_web_url};
use crate::{diagnostics, renderer_host::TabSuspension};
use std::time::{Duration, Instant};

const IDLE_INTERVAL: Duration = Duration::from_secs(15 * 60);
const CHECK_RETRY_INTERVAL: Duration = Duration::from_secs(5 * 60);
const SAVE_ERROR: &str = "tab-suspension-save-failed";

impl BrowserShell {
    pub(crate) fn tab_suspension_enabled(&self) -> bool {
        self.tab_suspension
    }

    pub(crate) fn tab_suspension_available(&self) -> bool {
        self.session_store.is_some()
    }

    pub(crate) fn tab_suspension_save_failed(&self) -> bool {
        self.session_save_error == Some(SAVE_ERROR)
    }

    pub(crate) fn set_tab_suspension(&mut self, enabled: bool) {
        let Some(store) = &self.session_store else {
            return;
        };
        self.session_save_error = None;
        let mut snapshot = self.saved_session();
        snapshot.tab_suspension = enabled;
        if let Err(error) = store.write_now(|store| store.checkpoint(snapshot)) {
            self.session_save_error = Some(SAVE_ERROR);
            diagnostics::event(&format!("tab.suspension.preference_save_failed={error}"));
            return;
        }
        self.tab_suspension = enabled;
        if !enabled {
            self.renderer.cancel_tab_activity_check();
        }
    }

    pub(super) fn poll_tab_suspension(&mut self, now: Instant) -> bool {
        let Some(store) = self.session_store.as_ref().filter(|_| self.tab_suspension) else {
            return false;
        };
        let Some(index) = self.tabs.iter().position(|tab| {
            tab.id != self.active_tab
                && tab.session.is_some()
                && tab.pinned_url.is_none()
                && !tab.audio_muted
                && !tab.renderer_stopped
                && tab
                    .last_active
                    .is_some_and(|last| now.duration_since(last) >= IDLE_INTERVAL)
                && tab.next_suspension_check.is_none_or(|next| now >= next)
        }) else {
            self.renderer.cancel_tab_activity_check();
            return false;
        };

        let tab = &self.tabs[index];
        let id = tab.id;
        let Some(url) = self
            .live_page_url_for_tab(tab)
            .filter(|url| is_web_url(url))
        else {
            self.tabs[index].next_suspension_check = Some(now + CHECK_RETRY_INTERVAL);
            return false;
        };

        let position = match self.renderer.check_tab_activity(id, &self.space_id, &url) {
            TabSuspension::Checking => return false,
            TabSuspension::Protected => {
                self.tabs[index].next_suspension_check = Some(now + CHECK_RETRY_INTERVAL);
                return false;
            }
            TabSuspension::Idle(position) => position,
        };

        let mut snapshot = self.saved_session();
        let Some(saved) = snapshot
            .spaces
            .iter_mut()
            .find(|space| space.id == self.space_id)
            .and_then(|space| space.tabs.iter_mut().find(|tab| tab.runtime_id == id))
            .filter(|tab| tab.url.as_deref() == Some(&url))
        else {
            return false;
        };

        // Preserve the fresh offset before retiring the browser that supplied it.
        let position = (position.x != 0 || position.y != 0).then_some(position);
        saved.scroll_position = position;
        let pdf_page = saved.pdf_page;
        if let Err(error) = store.write_now(|store| store.checkpoint(snapshot)) {
            self.tabs[index].next_suspension_check = Some(now + CHECK_RETRY_INTERVAL);
            diagnostics::event(&format!("tab.suspension.checkpoint_failed={error}"));
            return false;
        }
        let tab = &mut self.tabs[index];
        tab.restored_scroll = position;
        tab.restored_pdf_page = pdf_page;
        tab.restored_url = Some(url.clone());
        tab.session.take();
        self.renderer.suspend_tab(id, &url);
        diagnostics::event("tab.suspended");
        true
    }
}
