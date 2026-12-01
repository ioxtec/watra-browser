use super::BrowserShell;
use crate::address_suggestions::AddressAction;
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
    pub(crate) fn pin_tab(&mut self, id: u64) {
        let Some(url) = self.tab_page_url(id) else {
            return;
        };
        if !matches!(url::Url::parse(&url), Ok(parsed) if matches!(parsed.scheme(), "http" | "https"))
        {
            return;
        }
        if let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == id) {
            tab.pinned_url = Some(url);
        }
    }

    pub(crate) fn unpin_tab(&mut self, id: u64) {
        if let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == id) {
            tab.pinned_url = None;
        }
    }

    /// The native address editor queues submissions so tab policy runs here.
    pub(crate) fn flush_address_action(&mut self, window: &Window) -> bool {
        let pending = self.pending_address_action.borrow_mut().take();
        match pending {
            Some(AddressAction::Navigate(url)) => self.navigate_from_address(&url, window),
            Some(AddressAction::SwitchTab(id)) => self.activate_tab(id, window),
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
