use super::HistoryStore;
use rusqlite::params;
use std::time::{SystemTime, UNIX_EPOCH};

pub(crate) enum Removal<'a> {
    Visit(&'a str),
    Since(i64),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Period {
    Hour,
    Day,
    Week,
    All,
}

impl Period {
    pub(super) const OPTIONS: [Self; 4] = [Self::Hour, Self::Day, Self::Week, Self::All];

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Hour => "history-hour",
            Self::Day => "history-day",
            Self::Week => "history-week",
            Self::All => "history-all",
        }
    }

    fn start(self, now: i64) -> i64 {
        let hours = match self {
            Self::Hour => 1,
            Self::Day => 24,
            Self::Week => 168,
            Self::All => return i64::MIN,
        };
        now.saturating_sub(hours * 3_600_000)
    }

    pub(super) fn removal(self) -> Option<Removal<'static>> {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?;
        Some(Removal::Since(self.start(now.as_millis().try_into().ok()?)))
    }
}

impl HistoryStore {
    pub(crate) fn remove(
        &self,
        profile: &str,
        space: &str,
        tab: Option<&str>,
        removal: Removal<'_>,
    ) -> rusqlite::Result<usize> {
        // The window can outlive a Space switch. Always bind its original scope.
        match removal {
            Removal::Visit(id) => self.connection.execute(
                "DELETE FROM visits WHERE profile_id = ?1 AND space_id = ?2
                 AND (?3 IS NULL OR tab_id = ?3) AND id = ?4",
                params![profile, space, tab, id],
            ),
            Removal::Since(start) => self.connection.execute(
                "DELETE FROM visits WHERE profile_id = ?1 AND space_id = ?2
                 AND (?3 IS NULL OR tab_id = ?3) AND visited_at_ms >= ?4",
                params![profile, space, tab, start],
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::Visit;
    use rusqlite::Connection;

    fn add(store: &HistoryStore, profile: &str, space: &str, tab: &str, time: i64) -> Visit {
        let mut visit = Visit::new(
            profile,
            space,
            tab,
            "https://example.org/",
            String::new(),
            200,
        )
        .unwrap();
        visit.visited_at_ms = time;
        store.record(&visit).unwrap();
        visit
    }

    #[test]
    fn one_visit_is_scoped_even_when_urls_match() {
        let store = HistoryStore::initialize(Connection::open_in_memory().unwrap()).unwrap();
        let first = add(&store, "p", "s", "a", 1);
        let second = add(&store, "p", "s", "a", 2);
        let remove = |p, s, tab| store.remove(p, s, tab, Removal::Visit(&first.id)).unwrap();
        assert_eq!(remove("other", "s", None), 0);
        assert_eq!(remove("p", "other", None), 0);
        assert_eq!(remove("p", "s", Some("b")), 0);
        assert_eq!(remove("p", "s", Some("a")), 1);
        assert!(!store.update_title(&first.id, "Delayed title").unwrap());
        assert_eq!(store.recent("p", "s", 10).unwrap(), [second]);
    }

    #[test]
    fn time_ranges_include_the_boundary_and_extend_beyond_visible_rows() {
        let store = HistoryStore::initialize(Connection::open_in_memory().unwrap()).unwrap();
        let now = 1_000_000_000;
        for (period, hours) in [(Period::Hour, 1), (Period::Day, 24), (Period::Week, 168)] {
            assert_eq!(period.start(now), now - hours * 3_600_000);
        }
        let start = Period::Day.start(now);
        let old = add(&store, "p", "s", "a", start - 1);
        for offset in 0..205 {
            add(&store, "p", "s", "a", start + offset);
        }
        let other_tab = add(&store, "p", "s", "b", now);
        let other_space = add(&store, "p", "work", "a", now);
        let other_profile = add(&store, "q", "s", "a", now);
        assert_eq!(
            store
                .remove("p", "s", Some("a"), Removal::Since(start))
                .unwrap(),
            205
        );
        assert_eq!(store.recent("p", "s", 10).unwrap(), [other_tab, old]);
        assert_eq!(
            store
                .remove("p", "s", None, Period::All.removal().unwrap())
                .unwrap(),
            2
        );
        assert_eq!(store.recent("p", "work", 10).unwrap(), [other_space]);
        assert_eq!(store.recent("q", "s", 10).unwrap(), [other_profile]);
    }
}
