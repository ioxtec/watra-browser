use super::{BrowserShell, is_web_url};
use crate::address_suggestions::{AddressAction, TabTarget};
use gpui::Window;

/// Compare hosts exactly, apart from the conventional www alias.
fn same_site(anchor: &str, destination: &str) -> bool {
    let Ok(anchor) = url::Url::parse(anchor) else {
        return false;
    };
    let Ok(destination) = url::Url::parse(destination) else {
        return false;
    };
    let anchor_host = anchor
        .host_str()
        .map(|host| host.strip_prefix("www.").unwrap_or(host));
    let destination_host = destination
        .host_str()
        .map(|host| host.strip_prefix("www.").unwrap_or(host));
    anchor_host.is_some() && anchor_host == destination_host
}

impl BrowserShell {
    pub(crate) fn toggle_active_tab_pin(&mut self) {
        let id = self.active_tab;
        if self
            .tabs
            .iter()
            .any(|tab| tab.id == id && tab.pinned_url.is_some())
        {
            self.unpin_tab(id);
        } else {
            self.pin_tab(id);
        }
    }

    pub(crate) fn pin_tab(&mut self, id: u64) {
        let Some(url) = self.tab_page_url(id) else {
            return;
        };
        if !is_web_url(&url) {
            return;
        }
        self.set_tab_pin(id, Some(url));
    }

    pub(crate) fn unpin_tab(&mut self, id: u64) {
        self.set_tab_pin(id, None);
    }

    fn set_tab_pin(&mut self, id: u64, url: Option<String>) {
        let Some(index) = self.tabs.iter().position(|tab| tab.id == id) else {
            return;
        };
        if self.tabs[index].pinned_url == url {
            return;
        }
        self.session_save_error = None;
        let previous = std::mem::replace(&mut self.tabs[index].pinned_url, url);
        if let Some(store) = &self.session_store
            && let Err(error) = store.write_now(|store| store.save(self.saved_session()))
        {
            self.tabs[index].pinned_url = previous;
            self.session_save_error = Some("tab-pin-save-failed");
            crate::diagnostics::event(&format!("tab.pin.save_failed={error}"));
        }
    }

    pub(super) fn show_pinned_return(&self) -> bool {
        self.media_panel.card(self.active_tab).is_none()
            && self.pinned_address_to_restore().is_some()
    }

    fn pinned_address_to_restore(&self) -> Option<&str> {
        let tab = self.tabs.iter().find(|tab| tab.id == self.active_tab)?;
        let address = tab.pinned_url.as_deref()?;
        (self.page_url_for_tab(tab).as_deref() != Some(address)).then_some(address)
    }

    pub(crate) fn return_to_pinned_address(&mut self, window: &Window) {
        if let Some(address) = self.pinned_address_to_restore().map(str::to_owned) {
            self.navigate_from_address(&address, window);
        }
    }

    /// The native address editor queues submissions so tab policy runs here.
    pub(crate) fn flush_address_action(&mut self, window: &Window) -> bool {
        let pending = self.pending_address_action.borrow_mut().take();
        match pending {
            Some(AddressAction::Navigate(url)) => self.navigate_from_address(&url, window),
            Some(AddressAction::Tab(TabTarget::Open(id))) => self.activate_tab(id, window),
            Some(AddressAction::Tab(TabTarget::Closed(id))) => {
                if let Some(index) = self.recently_closed.iter().position(|tab| tab.id == id) {
                    self.reopen_closed_tab(index, window);
                }
            }
            Some(AddressAction::CancelEmpty) => {
                self.close_empty_tab(self.active_tab, window);
            }
            None => return false,
        }
        true
    }

    pub(crate) fn navigate_from_address(&mut self, url: &str, window: &Window) {
        self.pending_tab_id = None;
        let pinned_url = self
            .tabs
            .iter()
            .find(|tab| tab.id == self.active_tab)
            .and_then(|tab| tab.pinned_url.as_deref());
        if pinned_url.is_some_and(|anchor| !same_site(anchor, url)) {
            self.create_tab_at(window, Some(url));
        } else if self.navigation_core.borrow().is_none() {
            // Browser creation will use this tab's saved destination when the Space is ready.
            if !is_web_url(url) {
                return;
            }
            let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == self.active_tab) else {
                return;
            };
            if tab.restored_url.as_deref() != Some(url) {
                tab.restored_scroll = None;
                tab.restored_pdf_page = None;
            }
            tab.restored_url = Some(url.to_owned());
            tab.set_title(super::address_display::location_label(url), None);
            self.address_url = self.display_current_url();
            self.set_renderer_current_address();
            self.checkpoint_session("tab.navigate.pending");
        } else {
            self.navigate_to(url);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::same_site;

    #[test]
    fn pinned_tab_navigation_stays_on_its_host() {
        assert!(same_site(
            "https://example.com/start",
            "https://www.example.com/next"
        ));
        assert!(!same_site(
            "https://example.com",
            "https://other.example.com"
        ));
        assert!(!same_site(
            "https://example.com",
            "https://example.com.evil.test"
        ));
    }
}
