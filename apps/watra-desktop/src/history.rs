use crate::{
    browser_session::PageEventQueue, browser_shell::BrowserShell, diagnostics,
    session_store::SavedSession,
};
use gpui::{prelude::*, *};
#[cfg(test)]
use rusqlite::OptionalExtension;
use rusqlite::{Connection, params};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    path::Path,
    rc::Rc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;
use watra_engine_api::{MAX_PAGE_TITLE_CHARS, PageEvent};

/// A visit belongs to a profile and records the space and tab that produced it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Visit {
    pub(crate) id: String,
    pub(crate) profile_id: String,
    pub(crate) space_id: String,
    pub(crate) tab_id: String,
    pub(crate) url: String,
    pub(crate) title: String,
    pub(crate) visited_at_ms: i64,
    pub(crate) http_status: i32,
}

impl Visit {
    pub(crate) fn new(
        profile_id: &str,
        space_id: &str,
        tab_id: &str,
        url: String,
        title: String,
        http_status: i32,
    ) -> Option<Self> {
        let parsed = url::Url::parse(&url).ok()?;
        if !matches!(parsed.scheme(), "http" | "https") || url.len() > 8192 {
            return None;
        }
        let visited_at_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()?
            .as_millis()
            .try_into()
            .ok()?;
        let title = if title.trim().is_empty() {
            parsed.host_str().unwrap_or_default().to_owned()
        } else {
            title.chars().take(MAX_PAGE_TITLE_CHARS).collect()
        };
        Some(Self {
            id: Uuid::new_v4().to_string(),
            profile_id: profile_id.to_owned(),
            space_id: space_id.to_owned(),
            tab_id: tab_id.to_owned(),
            url,
            title,
            visited_at_ms,
            http_status,
        })
    }
}

/// History is separate from the small session snapshots and grows by visit.
pub(crate) struct HistoryStore {
    connection: Connection,
}

/// The first load of a restored tab recreates its renderer, not a new visit.
pub(crate) struct RestoredVisitFilter {
    initial_urls: HashMap<u64, String>,
}

impl RestoredVisitFilter {
    pub(crate) fn new(initial_urls: HashMap<u64, String>) -> Self {
        Self { initial_urls }
    }

    pub(crate) fn should_record(&mut self, tab_id: u64, url: &str) -> bool {
        self.initial_urls.remove(&tab_id).as_deref() != Some(url)
    }
}

pub(crate) fn start_event_tracking(
    cx: &mut App,
    browser_window: WindowHandle<BrowserShell>,
    page_events: PageEventQueue,
    history_store: Rc<RefCell<Option<HistoryStore>>>,
    saved: &SavedSession,
    quitting: Rc<Cell<bool>>,
) {
    let initial_urls = saved
        .spaces
        .iter()
        .flat_map(|space| &space.tabs)
        .filter_map(|tab| tab.url.clone().map(|url| (tab.runtime_id, url)))
        .collect();
    cx.spawn(async move |cx| {
        let mut restored = RestoredVisitFilter::new(initial_urls);
        // A tab needs at most one pending title while navigation events arrive.
        let mut titles = HashMap::<u64, (String, String)>::new();
        let mut last_visit = HashMap::<u64, (String, String)>::new();
        while !quitting.get() {
            Timer::after(Duration::from_millis(50)).await;
            let events = std::mem::take(&mut *page_events.borrow_mut());
            for (tab_id, event) in events {
                match event {
                    PageEvent::TitleChanged { url, title } => {
                        titles.insert(tab_id, (url.clone(), title.clone()));
                        let _ = browser_window.update(cx, |shell, _, cx| {
                            if shell.tab_page_url(tab_id).as_deref() == Some(url.as_str())
                                && shell.update_tab_title(tab_id, title.clone())
                            {
                                cx.notify();
                            }
                        });
                        if let Some((last_url, visit_id)) = last_visit.get(&tab_id)
                            && last_url == &url
                            && let Some(store) = history_store.borrow().as_ref()
                            && let Err(error) = store.update_title(visit_id, &title)
                        {
                            diagnostics::event(&format!("history.title_update.failed={error}"));
                        }
                    }
                    PageEvent::Loaded { url, http_status } => {
                        if !restored.should_record(tab_id, &url) {
                            continue;
                        }
                        let Ok(Some((profile, space, tab))) =
                            browser_window.update(cx, |shell, _, _| {
                                shell.history_context(tab_id).map(|(profile, space, tab)| {
                                    (profile.to_owned(), space.to_owned(), tab.to_owned())
                                })
                            })
                        else {
                            continue;
                        };
                        let title = titles
                            .remove(&tab_id)
                            .and_then(|(title_url, title)| (title_url == url).then_some(title))
                            .unwrap_or_default();
                        let Some(visit) =
                            Visit::new(&profile, &space, &tab, url.clone(), title, http_status)
                        else {
                            continue;
                        };
                        if let Some(store) = history_store.borrow().as_ref() {
                            match store.record(&visit) {
                                Ok(()) => {
                                    last_visit.insert(tab_id, (url, visit.id));
                                }
                                Err(error) => {
                                    diagnostics::event(&format!("history.record.failed={error}"))
                                }
                            }
                        }
                    }
                }
            }
        }
    })
    .detach();
}

impl HistoryStore {
    pub(crate) fn open(path: &Path) -> rusqlite::Result<Self> {
        let connection = Connection::open(path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
                .map_err(|error| rusqlite::Error::ToSqlConversionFailure(Box::new(error)))?;
        }
        Self::initialize(connection)
    }

    fn initialize(connection: Connection) -> rusqlite::Result<Self> {
        connection.busy_timeout(Duration::from_secs(2))?;
        let version: u32 = connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
        if version > 1 {
            return Err(rusqlite::Error::InvalidQuery);
        }
        connection.execute_batch(
            "CREATE TABLE IF NOT EXISTS visits (
                id TEXT PRIMARY KEY,
                profile_id TEXT NOT NULL,
                space_id TEXT NOT NULL,
                tab_id TEXT NOT NULL,
                url TEXT NOT NULL,
                title TEXT NOT NULL,
                visited_at_ms INTEGER NOT NULL,
                http_status INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS visits_profile_space_time
                ON visits(profile_id, space_id, visited_at_ms DESC);
            PRAGMA user_version = 1;",
        )?;
        Ok(Self { connection })
    }

    pub(crate) fn record(&self, visit: &Visit) -> rusqlite::Result<()> {
        self.connection.execute(
            "INSERT INTO visits
             (id, profile_id, space_id, tab_id, url, title, visited_at_ms, http_status)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                visit.id,
                visit.profile_id,
                visit.space_id,
                visit.tab_id,
                visit.url,
                visit.title,
                visit.visited_at_ms,
                visit.http_status
            ],
        )?;
        Ok(())
    }

    pub(crate) fn recent(
        &self,
        profile_id: &str,
        space_id: &str,
        limit: usize,
    ) -> rusqlite::Result<Vec<Visit>> {
        let mut statement = self.connection.prepare(
            "SELECT id, profile_id, space_id, tab_id, url, title, visited_at_ms, http_status
             FROM visits WHERE profile_id = ?1 AND space_id = ?2
             ORDER BY visited_at_ms DESC, rowid DESC LIMIT ?3",
        )?;
        statement
            .query_map(
                params![profile_id, space_id, limit.min(200) as i64],
                visit_from_row,
            )?
            .collect()
    }

    pub(crate) fn update_title(&self, visit_id: &str, title: &str) -> rusqlite::Result<bool> {
        let changed = self.connection.execute(
            "UPDATE visits SET title = ?1 WHERE id = ?2",
            params![
                title.chars().take(MAX_PAGE_TITLE_CHARS).collect::<String>(),
                visit_id
            ],
        )?;
        Ok(changed != 0)
    }

    #[cfg(test)]
    pub(crate) fn most_recent_for_tab(&self, tab_id: &str) -> rusqlite::Result<Option<Visit>> {
        self.connection
            .query_row(
                "SELECT id, profile_id, space_id, tab_id, url, title, visited_at_ms, http_status
                 FROM visits WHERE tab_id = ?1 ORDER BY visited_at_ms DESC, rowid DESC LIMIT 1",
                [tab_id],
                visit_from_row,
            )
            .optional()
    }
}

fn visit_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Visit> {
    Ok(Visit {
        id: row.get(0)?,
        profile_id: row.get(1)?,
        space_id: row.get(2)?,
        tab_id: row.get(3)?,
        url: row.get(4)?,
        title: row.get(5)?,
        visited_at_ms: row.get(6)?,
        http_status: row.get(7)?,
    })
}

pub(crate) struct HistoryView {
    pub(crate) visits: Vec<Visit>,
    pub(crate) space_id: String,
    pub(crate) browser_window: WindowHandle<BrowserShell>,
    pub(crate) title: String,
    pub(crate) empty_message: String,
}

impl Render for HistoryView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let list = div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(0x202328))
            .text_color(rgb(0xe6e7e9))
            .child(div().p_5().text_size(px(20.)).child(self.title.clone()));
        if self.visits.is_empty() {
            return list.child(
                div()
                    .px_5()
                    .text_color(rgb(0xa6abb4))
                    .child(self.empty_message.clone()),
            );
        }
        let mut rows = div().id("history-rows").flex_1().overflow_y_scroll();
        for (index, visit) in self.visits.iter().enumerate() {
            let url = visit.url.clone();
            let space_id = self.space_id.clone();
            let browser_window = self.browser_window;
            rows = rows.child(
                div()
                    .id(("history-row", index))
                    .mx_3()
                    .mb_1()
                    .px_3()
                    .py_2()
                    .rounded_md()
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(0x353a42)))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        let _ = browser_window.update(cx, |shell, window, cx| {
                            shell.navigate_history_visit(&space_id, &url, window);
                            cx.notify();
                        });
                    }))
                    .child(
                        div()
                            .text_size(px(14.))
                            .text_ellipsis()
                            .child(visit.title.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(0xa6abb4))
                            .text_ellipsis()
                            .child(visit.url.clone()),
                    ),
            );
        }
        list.child(rows)
    }
}

#[cfg(test)]
mod tests {
    use super::{HistoryStore, RestoredVisitFilter, Visit};
    use rusqlite::Connection;
    use std::collections::HashMap;

    fn store() -> HistoryStore {
        HistoryStore::initialize(Connection::open_in_memory().unwrap()).unwrap()
    }

    #[test]
    fn records_only_web_pages() {
        assert!(Visit::new("p", "s", "t", "data:text/html,hello".into(), "".into(), 200).is_none());
        assert!(Visit::new("p", "s", "t", "https://example.org/".into(), "".into(), 200).is_some());
    }

    #[test]
    fn keeps_visits_separate_by_profile() {
        let store = store();
        let first = Visit::new(
            "p1",
            "s",
            "t",
            "https://example.org/".into(),
            "".into(),
            200,
        )
        .unwrap();
        let second = Visit::new(
            "p2",
            "s",
            "t",
            "https://example.com/".into(),
            "".into(),
            200,
        )
        .unwrap();
        store.record(&first).unwrap();
        store.record(&second).unwrap();
        assert_eq!(store.recent("p1", "s", 10).unwrap(), vec![first]);
        assert_eq!(store.recent("p2", "s", 10).unwrap(), vec![second]);
    }

    #[test]
    fn keeps_visits_separate_by_space() {
        let store = store();
        let personal = Visit::new(
            "p",
            "personal",
            "t1",
            "https://example.org/".into(),
            "".into(),
            200,
        )
        .unwrap();
        let work = Visit::new(
            "p",
            "work",
            "t2",
            "https://example.com/".into(),
            "".into(),
            200,
        )
        .unwrap();
        store.record(&personal).unwrap();
        store.record(&work).unwrap();
        assert_eq!(store.recent("p", "personal", 10).unwrap(), vec![personal]);
        assert_eq!(store.recent("p", "work", 10).unwrap(), vec![work]);
    }

    #[test]
    fn updates_the_title_of_a_recorded_visit() {
        let store = store();
        let visit =
            Visit::new("p", "s", "t", "https://example.org/".into(), "".into(), 200).unwrap();
        store.record(&visit).unwrap();
        store.update_title(&visit.id, "Example page").unwrap();
        assert_eq!(
            store.most_recent_for_tab("t").unwrap().unwrap().title,
            "Example page"
        );
    }

    #[test]
    fn does_not_record_the_first_load_of_a_restored_url() {
        let mut filter =
            RestoredVisitFilter::new(HashMap::from([(7, "https://example.org/".into())]));
        assert!(!filter.should_record(7, "https://example.org/"));
        assert!(filter.should_record(7, "https://example.org/next"));
    }
}
