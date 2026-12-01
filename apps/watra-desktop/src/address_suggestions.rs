use crate::address_input::navigation_target;

pub(crate) const MAX_TAB_MATCHES: usize = 3;

pub(crate) enum AddressAction {
    Navigate(String),
    SwitchTab(u64),
}

pub(crate) struct TabCandidate {
    pub(crate) id: u64,
    pub(crate) title: String,
    address: String,
}

impl TabCandidate {
    pub(crate) fn blank(id: u64, title: &str) -> Self {
        Self {
            id,
            title: title.to_owned(),
            address: String::new(),
        }
    }

    pub(crate) fn new(id: u64, title: &str, url: &str) -> Option<Self> {
        let url = url::Url::parse(url).ok()?;
        if !matches!(url.scheme(), "http" | "https") {
            return None;
        }
        // Do not surface credentials, query strings or fragments in search results.
        use url::Position::{AfterPath, BeforeHost};
        Some(Self {
            id,
            title: title.to_owned(),
            address: url[BeforeHost..AfterPath].to_owned(),
        })
    }

    pub(crate) fn label(&self) -> String {
        if self.title.trim().is_empty() {
            self.address.clone()
        } else {
            self.title.clone()
        }
    }
}

/// State shared by keyboard handling and rendering. Row zero is the web action.
#[derive(Default)]
pub(crate) struct AddressSuggestions {
    tabs: Vec<TabCandidate>,
    matches: Vec<usize>,
    query: String,
    pub(crate) tabs_only: bool,
    pub(crate) selected: usize,
}

impl AddressSuggestions {
    pub(crate) fn reset(&mut self, tabs: Vec<TabCandidate>, query: &str, tabs_only: bool) {
        self.tabs = tabs;
        self.tabs_only = tabs_only;
        self.query = query.trim().to_owned();
        self.recompute();
    }

    pub(crate) fn set_query(&mut self, query: &str) -> bool {
        let query = query.trim();
        if self.query == query {
            return false;
        }
        self.query = query.to_owned();
        self.recompute();
        true
    }

    fn recompute(&mut self) {
        let query = self.query.to_lowercase();
        let query = query
            .strip_prefix("https://")
            .or_else(|| query.strip_prefix("http://"))
            .unwrap_or(&query);
        let query = query.strip_prefix("www.").unwrap_or(query);
        let terms: Vec<_> = query.split_whitespace().collect();
        let mut results = Vec::new();
        for (index, tab) in self.tabs.iter().enumerate() {
            let title = tab.title.to_lowercase();
            let address = tab.address.to_lowercase();
            let address = address.strip_prefix("www.").unwrap_or(&address);
            if terms
                .iter()
                .all(|term| title.contains(term) || address.contains(term))
            {
                let rank = if !query.is_empty()
                    && address.trim_end_matches('/') == query.trim_end_matches('/')
                {
                    0
                } else if title.starts_with(query) || address.starts_with(query) {
                    1
                } else {
                    2
                };
                results.push((rank, index));
            }
        }
        results.sort_unstable();
        self.matches = results
            .into_iter()
            .take(MAX_TAB_MATCHES)
            .map(|(_, index)| index)
            .collect();
        self.selected = self.first_enabled_row();
    }

    fn first_enabled_row(&self) -> usize {
        usize::from(self.tabs_only || (self.query.is_empty() && !self.matches.is_empty()))
    }

    pub(crate) fn tab_count(&self) -> usize {
        self.matches.len()
    }

    pub(crate) fn extra_rows(&self) -> usize {
        self.matches
            .len()
            .saturating_sub(usize::from(self.tabs_only))
    }

    pub(crate) fn tab_at_row(&self, row: usize) -> Option<&TabCandidate> {
        row.checked_sub(1)
            .and_then(|index| self.matches.get(index))
            .map(|&index| &self.tabs[index])
    }

    pub(crate) fn move_selection(&mut self, direction: isize) -> bool {
        let first = self.first_enabled_row();
        let count = self.matches.len() + 1 - first;
        if count <= 1 {
            return false;
        }
        self.selected = first
            + ((self.selected - first) as isize + direction).rem_euclid(count as isize) as usize;
        true
    }

    pub(crate) fn action(&self, row: usize) -> Option<AddressAction> {
        if row == 0 {
            if self.tabs_only {
                return None;
            }
            return navigation_target(&self.query)
                .map(|destination| AddressAction::Navigate(destination.into_url().to_string()));
        }
        self.tab_at_row(row)
            .map(|tab| AddressAction::SwitchTab(tab.id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_navigation_as_default_for_text_and_switches_only_when_selected() {
        let mut results = AddressSuggestions::default();
        results.reset(
            vec![
                TabCandidate::new(1, "Project notes", "https://docs.example/notes").unwrap(),
                TabCandidate::new(2, "Project review", "https://work.example/review").unwrap(),
            ],
            "PROJECT work.example",
            false,
        );
        assert_eq!(results.tab_count(), 1);
        assert!(matches!(
            results.action(results.selected),
            Some(AddressAction::Navigate(_))
        ));
        assert!(results.move_selection(1));
        assert!(matches!(
            results.action(results.selected),
            Some(AddressAction::SwitchTab(2))
        ));
        assert!(results.set_query(""));
        assert!(matches!(
            results.action(results.selected),
            Some(AddressAction::SwitchTab(1))
        ));
    }

    #[test]
    fn ignores_private_url_parts_and_internal_pages() {
        let mut results = AddressSuggestions::default();
        results.reset(
            vec![
                TabCandidate::new(
                    1,
                    "Notes",
                    "https://user:pass@example.com/notes?secret=value#fragment",
                )
                .unwrap(),
            ],
            "secret",
            true,
        );
        assert_eq!(results.tab_count(), 0);
        assert!(results.action(0).is_none());
        assert!(TabCandidate::new(2, "New tab", "about:blank").is_none());
    }

    #[test]
    fn exact_address_ranks_first_and_result_count_is_bounded() {
        let mut results = AddressSuggestions::default();
        let mut tabs = (1..=4)
            .map(|id| TabCandidate::new(id, "Example.com", "https://example.net").unwrap())
            .collect::<Vec<_>>();
        tabs.push(TabCandidate::new(5, "Work", "https://www.example.com").unwrap());
        results.reset(tabs, "https://www.example.com", true);
        assert_eq!(results.tab_count(), MAX_TAB_MATCHES);
        assert!(matches!(
            results.action(results.selected),
            Some(AddressAction::SwitchTab(5))
        ));
        assert!(results.move_selection(-1));
        assert_eq!(results.selected, MAX_TAB_MATCHES);
    }
}
