use super::{BrowserShell, BrowserTab};
use crate::diagnostics;

pub(crate) enum TabMoveDirection {
    Up,
    Down,
}

impl BrowserShell {
    pub(crate) fn new_tabs_first(&self) -> bool {
        self.new_tabs_first
    }

    pub(crate) fn set_new_tabs_first(&mut self, first: bool) {
        self.session_save_error = None;
        let previous = std::mem::replace(&mut self.new_tabs_first, first);
        if let Some(store) = &self.session_store
            && let Err(error) = store.write_now(|store| store.checkpoint(self.saved_session()))
        {
            self.new_tabs_first = previous;
            self.session_save_error = Some("tab-order-save-failed");
            diagnostics::event(&format!("tab.order.save_failed={error}"));
        }
    }

    pub(crate) fn tab_order_save_failed(&self) -> bool {
        self.session_save_error == Some("tab-order-save-failed")
    }

    pub(crate) fn move_active_tab(&mut self, direction: TabMoveDirection) {
        let Some(current) = self.tabs.iter().position(|tab| tab.id == self.active_tab) else {
            return;
        };
        let pinned = self.tabs[current].pinned_url.is_some();
        let group = self.tabs[current].group_id.as_deref();
        let same_group = |tab: &BrowserTab| {
            tab.pinned_url.is_some() == pinned && (pinned || tab.group_id.as_deref() == group)
        };
        let next = match direction {
            TabMoveDirection::Up => self.tabs[..current].iter().rposition(same_group),
            TabMoveDirection::Down => self.tabs[current + 1..]
                .iter()
                .position(same_group)
                .map(|offset| current + 1 + offset),
        };
        let Some(next) = next else {
            return;
        };
        self.session_save_error = None;
        self.tabs.swap(current, next);
        if let Some(store) = &self.session_store
            && let Err(error) = store.write_now(|store| store.checkpoint(self.saved_session()))
        {
            self.tabs.swap(current, next);
            self.session_save_error = Some("tab-move-save-failed");
            diagnostics::event(&format!("tab.move.save_failed={error}"));
        }
    }
}
