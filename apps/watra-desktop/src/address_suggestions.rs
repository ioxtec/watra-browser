use crate::address_input::{navigation_target, web_url_without_user_info};
use std::collections::HashSet;
use url::Url;

pub(crate) const MAX_ADDRESS_MATCHES: usize = 3;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum AddressAction {
    Navigate(String),
    Tab(TabTarget),
    CancelEmpty,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum TabTarget {
    Open(u64),
    Closed(String),
}

pub(crate) enum CandidateSource {
    Tab(TabTarget),
    Visit,
}

pub(crate) struct AddressCandidate {
    pub(crate) source: CandidateSource,
    title: String,
    url: Option<Url>,
}

impl AddressCandidate {
    pub(crate) fn blank(id: u64, title: &str) -> Self {
        Self {
            source: CandidateSource::Tab(TabTarget::Open(id)),
            title: title.to_owned(),
            url: None,
        }
    }

    pub(crate) fn tab(target: TabTarget, title: &str, url: &str) -> Option<Self> {
        Self::for_url(CandidateSource::Tab(target), title, url)
    }

    pub(crate) fn visit(title: &str, url: &str) -> Option<Self> {
        Self::for_url(CandidateSource::Visit, title, url)
    }

    fn for_url(source: CandidateSource, title: &str, address: &str) -> Option<Self> {
        Some(Self {
            source,
            title: title.to_owned(),
            url: Some(web_url_without_user_info(address)?),
        })
    }

    fn address(&self) -> &str {
        // Search and display only the host and path.
        use url::Position::{AfterPath, BeforeHost};
        self.url
            .as_ref()
            .map_or("", |url| &url[BeforeHost..AfterPath])
    }

    fn action(&self) -> Option<AddressAction> {
        match &self.source {
            CandidateSource::Tab(target) => Some(AddressAction::Tab(target.clone())),
            CandidateSource::Visit => self
                .url
                .as_ref()
                .map(|url| AddressAction::Navigate(url.to_string())),
        }
    }

    pub(crate) fn label(&self) -> String {
        if self.title.trim().is_empty() {
            self.address().to_owned()
        } else {
            self.title.clone()
        }
    }
}

/// State shared by keyboard handling and rendering. Row zero is the web action.
#[derive(Default)]
pub(crate) struct AddressSuggestions {
    pub(crate) engine: crate::address_input::SearchEngine,
    candidates: Vec<AddressCandidate>,
    matches: Vec<usize>,
    quick_switch_row: Option<usize>,
    query: String,
    pub(crate) tabs_only: bool,
    pub(crate) selected: usize,
}

impl AddressSuggestions {
    pub(crate) fn new(engine: crate::address_input::SearchEngine) -> Self {
        Self {
            engine,
            ..Self::default()
        }
    }

    pub(crate) fn reset(
        &mut self,
        candidates: Vec<AddressCandidate>,
        query: &str,
        tabs_only: bool,
    ) {
        self.candidates = candidates;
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
        // Full URLs can match exactly. Text search still uses only the title, host, and path.
        let exact_url = web_url_without_user_info(&self.query);
        let query = self.query.to_lowercase();
        let query = query
            .strip_prefix("https://")
            .or_else(|| query.strip_prefix("http://"))
            .unwrap_or(&query);
        let query = query.strip_prefix("www.").unwrap_or(query);
        let terms: Vec<_> = query.split_whitespace().collect();
        let mut results = Vec::new();
        for (index, candidate) in self.candidates.iter().enumerate() {
            let history = matches!(candidate.source, CandidateSource::Visit);
            if history && (self.tabs_only || terms.is_empty()) {
                continue;
            }
            let title = candidate.title.to_lowercase();
            let address = candidate.address().to_lowercase();
            let address = address.strip_prefix("www.").unwrap_or(&address);
            let exact = exact_url
                .as_ref()
                .is_some_and(|url| candidate.url.as_ref() == Some(url));
            if exact
                || terms
                    .iter()
                    .all(|term| title.contains(term) || address.contains(term))
            {
                let rank = if exact {
                    0
                } else if !query.is_empty()
                    && address.trim_end_matches('/') == query.trim_end_matches('/')
                {
                    1
                } else if title.starts_with(query) || address.starts_with(query) {
                    2
                } else {
                    3
                };
                let closed = matches!(candidate.source, CandidateSource::Tab(TabTarget::Closed(_)));
                results.push((history, rank, closed, index));
            }
        }
        results.sort_unstable();
        // Keep one recently closed tab visible before the user types a search.
        if self.tabs_only
            && self.query.is_empty()
            && let Some(index) = results.iter().position(|(_, _, closed, _)| *closed)
            && index >= MAX_ADDRESS_MATCHES
        {
            results.swap(MAX_ADDRESS_MATCHES - 1, index);
        }
        let mut seen_urls = HashSet::new();
        self.matches = results
            .into_iter()
            .filter_map(|(history, _, _, index)| {
                let url = self.candidates[index].url.as_ref();
                let first = seen_urls.insert(url);
                (!history || first).then_some(index)
            })
            .take(MAX_ADDRESS_MATCHES)
            .collect();
        self.quick_switch_row = if self.tabs_only || terms.is_empty() {
            None
        } else {
            self.matches
                .iter()
                .position(|&index| {
                    matches!(
                        self.candidates[index].source,
                        CandidateSource::Tab(TabTarget::Open(_))
                    )
                })
                .map(|index| index + 1)
        };
        self.selected = self.first_enabled_row();
    }

    fn first_enabled_row(&self) -> usize {
        usize::from(self.tabs_only || (self.query.is_empty() && !self.matches.is_empty()))
    }

    pub(crate) fn result_count(&self) -> usize {
        self.matches.len()
    }

    pub(crate) fn extra_rows(&self) -> usize {
        self.matches
            .len()
            .saturating_sub(usize::from(self.tabs_only))
    }

    pub(crate) fn candidate_at_row(&self, row: usize) -> Option<&AddressCandidate> {
        row.checked_sub(1)
            .and_then(|index| self.matches.get(index))
            .map(|&index| &self.candidates[index])
    }

    pub(crate) fn first_open_tab_row(&self) -> Option<usize> {
        self.quick_switch_row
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
            return navigation_target(&self.query, self.engine)
                .map(|destination| AddressAction::Navigate(destination.into_url().to_string()));
        }
        self.candidate_at_row(row)
            .and_then(AddressCandidate::action)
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
                AddressCandidate::tab(
                    TabTarget::Open(1),
                    "Project notes",
                    "https://docs.example/notes",
                )
                .unwrap(),
                AddressCandidate::tab(
                    TabTarget::Open(2),
                    "Project review",
                    "https://work.example/review",
                )
                .unwrap(),
            ],
            "PROJECT work.example",
            false,
        );
        assert_eq!(results.result_count(), 1);
        assert!(matches!(
            results.action(results.selected),
            Some(AddressAction::Navigate(_))
        ));
        assert!(results.move_selection(1));
        assert!(matches!(
            results.action(results.selected),
            Some(AddressAction::Tab(TabTarget::Open(2)))
        ));
        assert!(results.set_query(""));
        assert!(matches!(
            results.action(results.selected),
            Some(AddressAction::Tab(TabTarget::Open(1)))
        ));
    }

    #[test]
    fn ignores_private_url_parts_and_internal_pages() {
        let mut results = AddressSuggestions::default();
        results.reset(
            vec![
                AddressCandidate::tab(
                    TabTarget::Open(1),
                    "Notes",
                    "https://user:pass@example.com/notes?secret=value#fragment",
                )
                .unwrap(),
            ],
            "secret",
            true,
        );
        assert_eq!(results.result_count(), 0);
        assert!(results.action(0).is_none());
        assert!(AddressCandidate::tab(TabTarget::Open(2), "New tab", "about:blank").is_none());
    }

    #[test]
    fn exact_address_ranks_first_and_result_count_is_bounded() {
        let mut results = AddressSuggestions::default();
        let mut tabs = (1..=4)
            .map(|id| {
                AddressCandidate::tab(TabTarget::Open(id), "Example.com", "https://example.net")
                    .unwrap()
            })
            .collect::<Vec<_>>();
        tabs.push(
            AddressCandidate::tab(TabTarget::Open(5), "Work", "https://www.example.com").unwrap(),
        );
        results.reset(tabs, "https://www.example.com", true);
        assert_eq!(results.result_count(), MAX_ADDRESS_MATCHES);
        assert!(matches!(
            results.action(results.selected),
            Some(AddressAction::Tab(TabTarget::Open(5)))
        ));
        assert!(results.move_selection(-1));
        assert_eq!(results.selected, MAX_ADDRESS_MATCHES);
    }

    #[test]
    fn refreshing_after_deletion_drops_the_selected_visit_but_keeps_open_tabs() {
        let tab = || {
            AddressCandidate::tab(TabTarget::Open(7), "Notes", "https://notes.example/").unwrap()
        };
        let visit = AddressCandidate::visit("Old notes", "https://archive.example/").unwrap();
        let mut results = AddressSuggestions::default();
        results.reset(vec![tab(), visit], "notes", false);
        assert!(results.move_selection(-1));
        assert_eq!(
            results.action(results.selected),
            Some(AddressAction::Navigate("https://archive.example/".into()))
        );
        results.reset(vec![tab()], "notes", false);
        assert_eq!(results.selected, 0);
        assert_eq!(
            results.action(1),
            Some(AddressAction::Tab(TabTarget::Open(7)))
        );
        assert_eq!(results.action(2), None);
    }

    #[test]
    fn address_history_matches_after_open_tabs_and_hides_duplicate_visits() {
        let mut results = AddressSuggestions::default();
        results.reset(
            vec![
                AddressCandidate::tab(
                    TabTarget::Open(1),
                    "Project overview",
                    "https://example.com/overview",
                )
                .unwrap(),
                AddressCandidate::visit("Project overview", "https://example.com/overview")
                    .unwrap(),
                AddressCandidate::visit(
                    "Project archive",
                    "https://user:pass@example.com/archive?year=2025#logs",
                )
                .unwrap(),
                AddressCandidate::visit(
                    "Project archive (old title)",
                    "https://example.com/archive?year=2025#logs",
                )
                .unwrap(),
                AddressCandidate::visit("Project archive", "https://example.com/archive?year=2024")
                    .unwrap(),
            ],
            "project",
            false,
        );
        assert_eq!(results.selected, 0);
        assert_eq!(results.result_count(), 3);
        assert_eq!(
            results.action(1),
            Some(AddressAction::Tab(TabTarget::Open(1)))
        );
        assert_eq!(
            results.action(2),
            Some(AddressAction::Navigate(
                "https://example.com/archive?year=2025#logs".into()
            ))
        );
        assert_eq!(
            results.action(3),
            Some(AddressAction::Navigate(
                "https://example.com/archive?year=2024".into()
            ))
        );
        results.set_query("year");
        assert_eq!(results.result_count(), 0);
        results.set_query("");
        assert_eq!(results.result_count(), 1);
    }

    #[test]
    fn dedicated_tab_search_excludes_history_matches() {
        let mut results = AddressSuggestions::default();
        results.reset(
            vec![AddressCandidate::visit("Project archive", "https://example.com/").unwrap()],
            "archive",
            true,
        );
        assert_eq!(results.result_count(), 0);
        assert!(results.action(results.selected).is_none());
    }

    #[test]
    fn quick_switch_uses_the_best_open_match_and_skips_history() {
        let mut results = AddressSuggestions::default();
        results.reset(
            vec![
                AddressCandidate::tab(TabTarget::Open(1), "Other", "https://example.net/").unwrap(),
                AddressCandidate::tab(TabTarget::Open(2), "Selected", "https://example.com/")
                    .unwrap(),
                AddressCandidate::visit("Archive", "https://example.org/archive").unwrap(),
            ],
            "example.com",
            false,
        );
        assert_eq!(
            results
                .first_open_tab_row()
                .and_then(|row| results.action(row)),
            Some(AddressAction::Tab(TabTarget::Open(2)))
        );
        assert!(matches!(
            results.action(results.selected),
            Some(AddressAction::Navigate(_))
        ));
        results.set_query("archive");
        assert!(results.first_open_tab_row().is_none());
        for prefix in ["", "https://", "HTTP://www.", "WWW."] {
            results.set_query(prefix);
            assert!(results.first_open_tab_row().is_none());
        }
    }

    #[test]
    fn a_complete_url_finds_its_open_tab_without_indexing_the_query_or_fragment() {
        let address = "https://docs.example/Notes?view=daily#agenda";
        let mut results = AddressSuggestions::default();
        results.reset(
            vec![
                AddressCandidate::tab(
                    TabTarget::Open(1),
                    "Other notes",
                    "https://docs.example/notes?view=daily#agenda",
                )
                .unwrap(),
                AddressCandidate::tab(TabTarget::Open(2), "Notes", address).unwrap(),
            ],
            address,
            false,
        );
        assert_eq!(
            results
                .first_open_tab_row()
                .and_then(|row| results.action(row)),
            Some(AddressAction::Tab(TabTarget::Open(2)))
        );
        results.set_query("daily agenda");
        assert!(results.first_open_tab_row().is_none());
    }

    #[test]
    fn tab_search_surfaces_the_latest_closed_tab_and_can_find_older_ones() {
        let latest = TabTarget::Closed(String::from("latest"));
        let older = TabTarget::Closed(String::from("older"));
        let mut tabs = (1..=4)
            .map(|id| AddressCandidate::blank(id, "Open tab"))
            .collect::<Vec<_>>();
        tabs.push(AddressCandidate::tab(latest.clone(), "Latest", "https://example.com/").unwrap());
        tabs.push(
            AddressCandidate::tab(older.clone(), "Older", "https://example.com/older").unwrap(),
        );
        let mut results = AddressSuggestions::default();
        results.reset(tabs, "", true);
        assert!(matches!(
            results.action(1),
            Some(AddressAction::Tab(TabTarget::Open(1)))
        ));
        assert!(
            matches!(results.action(MAX_ADDRESS_MATCHES), Some(AddressAction::Tab(target)) if target == latest)
        );

        results.set_query("example.com/older");
        assert_eq!(results.result_count(), 1);
        assert!(
            matches!(results.action(results.selected), Some(AddressAction::Tab(target)) if target == older)
        );
    }
}
