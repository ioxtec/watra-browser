mod removal;

use crate::{
    address_input::web_url_without_user_info,
    browser_session::{TabEvent, TabEventQueue},
    browser_shell::{BrowserShell, SpaceNavigationTarget},
    diagnostics,
    localization::Localization,
    session_store::SavedSession,
};
use gpui::{prelude::*, *};
use removal::Period;
pub(crate) use removal::Removal;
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
        url: &str,
        title: String,
        http_status: i32,
    ) -> Option<Self> {
        if crate::session_store::is_private_space(space_id) || url.len() > 8192 {
            return None;
        }
        let url = web_url_without_user_info(url)?;
        let visited_at_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()?
            .as_millis()
            .try_into()
            .ok()?;
        let title = if title.trim().is_empty() {
            url.host_str().unwrap_or_default().to_owned()
        } else {
            title.chars().take(MAX_PAGE_TITLE_CHARS).collect()
        };
        Some(Self {
            id: Uuid::new_v4().to_string(),
            profile_id: profile_id.to_owned(),
            space_id: space_id.to_owned(),
            tab_id: tab_id.to_owned(),
            url: url.into(),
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

pub(crate) struct TabEventTracker {
    events: TabEventQueue,
    history: Option<Rc<HistoryStore>>,
    profile_id: String,
    restored: RestoredVisitFilter,
    titles: HashMap<u64, (String, String)>,
    last_visit: HashMap<u64, (String, String)>,
    checkpoint_requested: Rc<Cell<bool>>,
}

pub(crate) fn start_event_tracking(
    cx: &mut App,
    browser_window: WindowHandle<BrowserShell>,
    events: TabEventQueue,
    history: Option<Rc<HistoryStore>>,
    saved: &SavedSession,
    quitting: Rc<Cell<bool>>,
    checkpoint_requested: Rc<Cell<bool>>,
) -> Rc<RefCell<TabEventTracker>> {
    let initial_urls = saved
        .spaces
        .iter()
        .flat_map(|space| &space.tabs)
        .filter_map(|tab| tab.url.clone().map(|url| (tab.runtime_id, url)))
        .collect();
    let tracker = Rc::new(RefCell::new(TabEventTracker {
        events,
        history,
        profile_id: saved.profile_id.clone(),
        restored: RestoredVisitFilter::new(initial_urls),
        titles: HashMap::new(),
        last_visit: HashMap::new(),
        checkpoint_requested,
    }));
    let polling = tracker.clone();
    cx.spawn(async move |cx| {
        while !quitting.get() {
            Timer::after(Duration::from_millis(50)).await;
            if quitting.get() {
                break;
            }
            if polling.borrow().events.borrow().is_empty() {
                continue;
            }
            if browser_window
                .update(cx, |shell, window, cx| {
                    polling.borrow_mut().drain(shell, window, cx, false);
                })
                .is_err()
            {
                break;
            }
        }
    })
    .detach();
    tracker
}

impl TabEventTracker {
    pub(crate) fn drain(
        &mut self,
        shell: &mut BrowserShell,
        window: &mut Window,
        cx: &mut Context<BrowserShell>,
        quitting: bool,
    ) {
        let events = std::mem::take(&mut *self.events.borrow_mut());
        // A completed load can be queued before the tab is removed from the shell.
        let closed_tabs: HashMap<_, _> = events
            .iter()
            .filter_map(|(id, event)| match event {
                TabEvent::Closed {
                    space_id,
                    stable_id,
                } => Some((*id, (space_id.clone(), stable_id.clone()))),
                TabEvent::Page(_) | TabEvent::Suspended { .. } => None,
            })
            .collect();
        for (tab_id, event) in events {
            match event {
                TabEvent::Closed { .. } => {
                    self.restored.initial_urls.remove(&tab_id);
                    self.titles.remove(&tab_id);
                    self.last_visit.remove(&tab_id);
                }
                TabEvent::Suspended { url } => {
                    self.restored.initial_urls.insert(tab_id, url);
                    self.titles.remove(&tab_id);
                    self.last_visit.remove(&tab_id);
                }
                TabEvent::Page(PageEvent::DocumentStarted) => {
                    // A reload can reuse the URL while changing the document and its title.
                    self.titles.remove(&tab_id);
                    self.last_visit.remove(&tab_id);
                }
                TabEvent::Page(PageEvent::RendererAvailabilityChanged { available }) => {
                    if !quitting && shell.update_renderer_availability(tab_id, available) {
                        cx.notify();
                    }
                }
                TabEvent::Page(PageEvent::CancelPressed) => {
                    if !quitting && shell.close_empty_tab(tab_id, window) {
                        cx.notify();
                    }
                }
                TabEvent::Page(PageEvent::AddressChanged { url }) => {
                    shell.update_window_origin(tab_id, &url);
                    if !quitting
                        && self.restored.initial_urls.get(&tab_id) != Some(&url)
                        && shell.tab_page_url(tab_id).as_deref() == Some(url.as_str())
                    {
                        self.checkpoint_requested.set(true);
                    }
                }
                TabEvent::Page(PageEvent::PeekAtLink { url }) => {
                    if !quitting {
                        shell.open_peek(tab_id, &url, window);
                        cx.notify();
                    }
                }
                TabEvent::Page(PageEvent::OpenLinkInBackground { url }) => {
                    if !quitting {
                        shell.open_background_link(tab_id, &url, window);
                        cx.notify();
                    }
                }
                TabEvent::Page(PageEvent::TitleChanged { url, title }) => {
                    self.titles.insert(tab_id, (url.clone(), title.clone()));
                    if shell.tab_page_url(tab_id).as_deref() == Some(url.as_str())
                        && shell.update_tab_title(tab_id, &url, title.clone())
                    {
                        cx.notify();
                    }
                    if let Some((last_url, visit_id)) = self.last_visit.get(&tab_id)
                        && last_url == &url
                        && let Some(store) = self.history.as_deref()
                        && let Err(error) = store.update_title(visit_id, &title)
                    {
                        diagnostics::event(&format!("history.title_update.failed={error}"));
                    }
                }
                TabEvent::Page(PageEvent::Loaded { url, http_status }) => {
                    if !self.restored.should_record(tab_id, &url) {
                        continue;
                    }
                    let identity = shell
                        .tab_identity(tab_id)
                        .map(|(space, tab)| (space.to_owned(), tab.to_owned()))
                        .or_else(|| closed_tabs.get(&tab_id).cloned());
                    let Some((space, tab)) = identity else {
                        continue;
                    };
                    let title = self
                        .titles
                        .remove(&tab_id)
                        .and_then(|(title_url, title)| (title_url == url).then_some(title))
                        .unwrap_or_default();
                    let Some(visit) =
                        Visit::new(&self.profile_id, &space, &tab, &url, title, http_status)
                    else {
                        continue;
                    };
                    if let Some(store) = self.history.as_deref() {
                        match store.record(&visit) {
                            Ok(()) => {
                                self.last_visit.insert(tab_id, (url, visit.id));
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
}

impl HistoryStore {
    pub(crate) fn open(path: &Path) -> rusqlite::Result<Self> {
        Self::initialize(crate::profile_database::open(path)?)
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
            CREATE INDEX IF NOT EXISTS visits_profile_space_tab_time
                ON visits(profile_id, space_id, tab_id, visited_at_ms DESC);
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

    pub(crate) fn recent_for_tab(
        &self,
        profile_id: &str,
        space_id: &str,
        tab_id: &str,
        limit: usize,
    ) -> rusqlite::Result<Vec<Visit>> {
        let mut statement = self.connection.prepare(
            "SELECT id, profile_id, space_id, tab_id, url, title, visited_at_ms, http_status
             FROM visits WHERE profile_id = ?1 AND space_id = ?2 AND tab_id = ?3
             ORDER BY visited_at_ms DESC, rowid DESC LIMIT ?4",
        )?;
        statement
            .query_map(
                params![profile_id, space_id, tab_id, limit.min(200) as i64],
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
}

fn visit_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Visit> {
    let mut url: String = row.get(4)?;
    // Older history databases may still contain URL user information.
    if url.contains('@')
        && let Some(clean) = web_url_without_user_info(&url)
    {
        url = clean.into();
    }
    Ok(Visit {
        id: row.get(0)?,
        profile_id: row.get(1)?,
        space_id: row.get(2)?,
        tab_id: row.get(3)?,
        url,
        title: row.get(5)?,
        visited_at_ms: row.get(6)?,
        http_status: row.get(7)?,
    })
}

#[derive(Clone, Copy)]
pub(crate) enum Scope {
    Space,
    ActiveTab,
}

struct HistoryHeading {
    label: String,
    space_name: String,
    tab_title: Option<String>,
}

impl HistoryHeading {
    fn text(&self) -> String {
        match &self.tab_title {
            Some(tab) => format!("{} — {} — {tab}", self.label, self.space_name),
            None => format!("{} — {}", self.label, self.space_name),
        }
    }
}

struct HistoryVisits {
    rows: Vec<Visit>,
    empty_message: String,
}

impl HistoryVisits {
    fn read(shell: &BrowserShell, space_id: &str, tab_id: Option<&str>) -> Self {
        let visits = shell.history_visits(space_id, tab_id, 100);
        let empty_key = match (&visits, tab_id) {
            (None, _) => "history-unavailable",
            (Some(_), Some(_)) => "history-tab-empty",
            (Some(_), None) => "history-empty",
        };
        Self {
            rows: visits.unwrap_or_default(),
            empty_message: shell.localization.text(empty_key),
        }
    }
}

pub(crate) fn open(browser_window: WindowHandle<BrowserShell>, scope: Scope, cx: &mut App) {
    let Ok(Some((space_id, tab_id, heading, visits, locale))) =
        browser_window.read_with(cx, |shell, _| {
            let (label, tab_id, tab_title) = match scope {
                Scope::Space => (shell.localization.text("history-title"), None, None),
                Scope::ActiveTab => {
                    let (tab_id, tab_title) = shell.active_tab_history_identity()?;
                    (
                        shell.localization.text("history-tab-title"),
                        Some(tab_id.to_owned()),
                        Some(tab_title.to_owned()),
                    )
                }
            };
            let space_id = shell.active_space_id();
            let visits = HistoryVisits::read(shell, space_id, tab_id.as_deref());
            Some((
                space_id.to_owned(),
                tab_id,
                HistoryHeading {
                    label,
                    space_name: shell.active_space_name().to_owned(),
                    tab_title,
                },
                visits,
                shell.localization.locale().clone(),
            ))
        })
    else {
        return;
    };
    let existing = cx
        .windows()
        .into_iter()
        .filter_map(|window| window.downcast::<HistoryView>())
        .find(|window| {
            window
                .read_with(cx, |view, _| view.space_id == space_id)
                .unwrap_or(false)
        });
    let title = heading.text();
    if let Some(window) = existing {
        let _ = window.update(cx, |view, window, cx| {
            window.set_window_title(&title);
            view.heading = heading;
            view.tab_id = tab_id;
            view.visits = visits;
            view.clear = None;
            view.failed = false;
            window.activate_window();
            cx.notify();
        });
        return;
    }

    let Ok(browser) = browser_window.entity(cx) else {
        return;
    };
    let _ = cx.open_window(
        WindowOptions {
            titlebar: Some(TitlebarOptions {
                title: Some(title.clone().into()),
                ..Default::default()
            }),
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(720.), px(580.)),
                cx,
            ))),
            ..Default::default()
        },
        move |window, cx| {
            cx.new(|cx: &mut Context<HistoryView>| {
                let browser_subscription =
                    cx.observe_in(&browser, window, |view, browser, window, cx| {
                        let Some(name) = browser.read(cx).name_of_space(&view.space_id) else {
                            window.remove_window();
                            return;
                        };
                        if view.heading.space_name != name {
                            view.heading.space_name = name.to_owned();
                            window.set_window_title(&view.heading.text());
                            cx.notify();
                        }
                    });
                HistoryView {
                    visits,
                    space_id,
                    tab_id,
                    browser_window,
                    heading,
                    localization: Localization::for_locale(locale),
                    clear: None,
                    failed: false,
                    _browser_subscription: browser_subscription,
                }
            })
        },
    );
}

struct HistoryView {
    visits: HistoryVisits,
    space_id: String,
    tab_id: Option<String>,
    browser_window: WindowHandle<BrowserShell>,
    heading: HistoryHeading,
    localization: Localization,
    clear: Option<Period>,
    failed: bool,
    _browser_subscription: Subscription,
}

fn button(id: impl Into<ElementId>, text: String) -> Stateful<Div> {
    styled_button(id, text, 0x30353d, 0x414854)
}

fn styled_button(
    id: impl Into<ElementId>,
    text: String,
    background: u32,
    hover: u32,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex_shrink_0()
        .rounded_md()
        .px_3()
        .py_1()
        .bg(rgb(background))
        .hover(move |style| style.bg(rgb(hover)))
        .cursor_pointer()
        .text_sm()
        .child(text)
}

impl HistoryView {
    fn remove(&mut self, removal: Removal<'_>, cx: &mut Context<Self>) {
        let result = self.browser_window.update(cx, |shell, _, cx| {
            let removed = shell.remove_history(&self.space_id, self.tab_id.as_deref(), removal);
            if removed {
                cx.notify();
            }
            removed
        });
        if matches!(result, Ok(true)) {
            self.refresh(cx);
        } else {
            self.failed = true;
            cx.notify();
        }
    }

    fn clear_controls(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let text = |key| self.localization.text(key);
        let mut bar = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .px_5()
            .pb_3()
            .text_sm();
        for period in Period::OPTIONS {
            let key = period.label();
            bar = bar.child(
                button(key, text(key))
                    .when(self.clear == Some(period), |b| b.bg(rgb(0x405a74)))
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.clear = Some(period);
                        cx.notify();
                    })),
            );
        }
        let scope = if self.tab_id.is_some() {
            "history-clear-tab"
        } else {
            "history-clear-space"
        };
        div().flex().flex_col().child(bar).child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .px_5()
                .pb_3()
                .text_sm()
                .child(div().flex_1().child(text(scope)))
                .child(
                    button("history-cancel", text("space-cancel")).on_click(cx.listener(
                        |view, _, _, cx| {
                            view.clear = None;
                            cx.notify();
                        },
                    )),
                )
                .child(
                    styled_button(
                        "history-confirm",
                        text("history-confirm"),
                        0x993636,
                        0xb64444,
                    )
                    .on_click(cx.listener(|view, _, _, cx| {
                        if let Some(removal) = view.clear.and_then(Period::removal) {
                            view.remove(removal, cx);
                        } else {
                            view.failed = true;
                            cx.notify();
                        }
                    })),
                ),
        )
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        let Ok(Some(visits)) = self.browser_window.read_with(cx, |shell, _| {
            shell
                .has_space(&self.space_id)
                .then(|| HistoryVisits::read(shell, &self.space_id, self.tab_id.as_deref()))
        }) else {
            return;
        };
        self.failed = false;
        self.clear = None;
        self.visits = visits;
        cx.notify();
    }
}

impl Render for HistoryView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let list = div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(0x202328))
            .text_color(rgb(0xe6e7e9))
            .child(
                div()
                    .p_5()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_size(px(20.))
                            .text_ellipsis()
                            .child(self.heading.text()),
                    )
                    .when(
                        !self.visits.rows.is_empty() && self.clear.is_none(),
                        |bar| {
                            bar.child(
                                button("history-clear", self.localization.text("history-clear"))
                                    .on_click(cx.listener(|view, _, _, cx| {
                                        view.clear = Some(Period::Hour);
                                        cx.notify();
                                    })),
                            )
                        },
                    )
                    .child(
                        button("history-refresh", self.localization.text("history-refresh"))
                            .on_click(cx.listener(|view, _, _, cx| view.refresh(cx))),
                    ),
            )
            .when(self.clear.is_some(), |list| {
                list.child(self.clear_controls(cx))
            })
            .when(self.failed, |list| {
                list.child(
                    div()
                        .px_5()
                        .pb_2()
                        .text_color(rgb(0xffaaaa))
                        .child(self.localization.text("history-remove-failed")),
                )
            });
        if self.visits.rows.is_empty() {
            return list.child(
                div()
                    .px_5()
                    .text_color(rgb(0xa6abb4))
                    .child(self.visits.empty_message.clone()),
            );
        }
        let mut rows = div().id("history-rows").flex_1().overflow_y_scroll();
        let remove_label = self.localization.text("history-remove");
        for (index, visit) in self.visits.rows.iter().enumerate() {
            let url = visit.url.clone();
            let space_id = self.space_id.clone();
            let browser_window = self.browser_window;
            let open_visit = move |target, cx: &mut App| {
                let space_id = space_id.clone();
                let url = url.clone();
                cx.defer(move |cx| {
                    let _ = browser_window.update(cx, |shell, window, cx| {
                        if shell.navigate_in_space(&space_id, &url, target, window) {
                            window.activate_window();
                            cx.notify();
                        }
                    });
                });
            };
            let open_new_tab = open_visit.clone();
            let visit_id = visit.id.clone();
            rows = rows.child(
                div()
                    .flex()
                    .items_center()
                    .pr_5()
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .id(("history-row", index))
                            .mx_3()
                            .mb_1()
                            .px_3()
                            .py_2()
                            .rounded_md()
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(0x353a42)))
                            .on_click(move |event, _, cx| {
                                let target = if event.modifiers().platform {
                                    SpaceNavigationTarget::NewTab
                                } else {
                                    SpaceNavigationTarget::CurrentTab
                                };
                                open_visit(target, cx);
                            })
                            .on_mouse_up(MouseButton::Middle, move |_, _, cx| {
                                open_new_tab(SpaceNavigationTarget::NewTab, cx);
                            })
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
                    )
                    .child(
                        button(("remove-visit", index), remove_label.clone()).on_click(
                            cx.listener(move |view, _, _, cx| {
                                view.remove(Removal::Visit(&visit_id), cx);
                            }),
                        ),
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
        assert!(Visit::new("p", "s", "t", "data:text/html,hello", "".into(), 200).is_none());
        assert!(Visit::new("p", "s", "t", "https://example.org/", "".into(), 200).is_some());
    }

    #[test]
    fn new_and_legacy_history_addresses_omit_user_information() {
        let store = store();
        let raw = "https://someone:password@example.org/path?view=1#heading";
        let clean = "https://example.org/path?view=1#heading";
        let mut visit = Visit::new("p", "s", "t", raw, "".into(), 200).unwrap();
        assert_eq!(visit.url, clean);

        visit.url = raw.into();
        store.record(&visit).unwrap();
        assert_eq!(store.recent("p", "s", 1).unwrap()[0].url, clean);
        assert_eq!(
            store.recent_for_tab("p", "s", "t", 1).unwrap()[0].url,
            clean
        );
    }

    #[cfg(unix)]
    #[test]
    fn history_database_cannot_reuse_another_profiles_file() {
        use std::{fs, os::unix::fs::symlink};

        let root =
            std::env::temp_dir().join(format!("watra-history-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&root).unwrap();
        let original = root.join("original.sqlite3");
        let symbolic = root.join("symbolic.sqlite3");
        let hard = root.join("hard.sqlite3");
        drop(HistoryStore::open(&original).unwrap());
        let initial = fs::read(&original).unwrap();
        symlink(&original, &symbolic).unwrap();
        fs::hard_link(&original, &hard).unwrap();

        assert!(HistoryStore::open(&symbolic).is_err());
        assert!(HistoryStore::open(&hard).is_err());
        assert_eq!(fs::read(&original).unwrap(), initial);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn private_visits_are_rejected_even_for_already_closed_tabs() {
        let space = crate::session_store::private_space_id();
        assert!(
            Visit::new(
                "profile",
                &space,
                "tab",
                "https://example.org",
                String::new(),
                200
            )
            .is_none()
        );
    }

    #[test]
    fn keeps_visits_separate_by_profile() {
        let store = store();
        let first = Visit::new("p1", "s", "t", "https://example.org/", "".into(), 200).unwrap();
        let second = Visit::new("p2", "s", "t", "https://example.com/", "".into(), 200).unwrap();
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
            "https://example.org/",
            "".into(),
            200,
        )
        .unwrap();
        let work = Visit::new("p", "work", "t2", "https://example.com/", "".into(), 200).unwrap();
        store.record(&personal).unwrap();
        store.record(&work).unwrap();
        assert_eq!(store.recent("p", "personal", 10).unwrap(), vec![personal]);
        assert_eq!(store.recent("p", "work", 10).unwrap(), vec![work]);
    }

    #[test]
    fn updates_the_title_of_a_recorded_visit() {
        let store = store();
        let visit = Visit::new("p", "s", "t", "https://example.org/", "".into(), 200).unwrap();
        store.record(&visit).unwrap();
        store.update_title(&visit.id, "Example page").unwrap();
        assert_eq!(
            store.recent_for_tab("p", "s", "t", 1).unwrap()[0].title,
            "Example page"
        );
    }

    #[test]
    fn tab_history_only_reads_its_profile_space_and_stable_tab_id() {
        let store = store();
        let mut visits = Vec::new();
        for (profile, space, tab) in [
            ("p", "s", "t"),
            ("other", "s", "t"),
            ("p", "other", "t"),
            ("p", "s", "other"),
            ("p", "s", "t"),
        ] {
            let mut visit =
                Visit::new(profile, space, tab, "https://example.org/", "".into(), 200).unwrap();
            visit.visited_at_ms = 42;
            store.record(&visit).unwrap();
            visits.push(visit);
        }
        assert_eq!(
            store.recent_for_tab("p", "s", "t", 2).unwrap(),
            vec![visits[4].clone(), visits[0].clone()]
        );
        assert_eq!(
            store.recent_for_tab("p", "s", "t", 1).unwrap(),
            vec![visits[4].clone()]
        );
        assert!(
            store
                .recent_for_tab("p", "s", "missing", 2)
                .unwrap()
                .is_empty()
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
