use crate::{
    address_input::navigation_target,
    address_layout::{TRAFFIC_LIGHT_LEFT, TRAFFIC_LIGHT_TOP},
    bookmarks::{self, BookmarkStore},
    browser_session::TabEventQueue,
    browser_shell::{
        self, AddressInteraction, BrowserProfile, BrowserShell, LinkFormat, TabMoveDirection,
    },
    cef_application, cef_pump, diagnostics,
    history::{self, HistoryStore},
    localization::Localization,
    platform::macos::{
        address_editor::AddressLabels,
        renderer_host::{CefRendererDependencies, CefRendererHost, close_embedded_browser},
        window_chrome::{front_native_window, native_window},
    },
    renderer_host::TerminalPresentation,
    session_store::{SavedSession, SessionPersistence, SessionStore},
    settings,
};
use gpui::{prelude::*, *};
use objc2::rc::Retained;
use objc2_app_kit::NSWindow;
use std::{
    cell::{Cell, RefCell},
    fs, io,
    os::unix::fs::DirBuilderExt,
    path::PathBuf,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};
use uuid::Uuid;
use watra_engine_cef::BrowserTracker;

const SESSION_SAVE_INTERVAL: Duration = Duration::from_millis(500);
const SHUTDOWN_SCROLL_TIMEOUT: Duration = Duration::from_millis(150);

actions!(
    watra,
    [
        Quit,
        FocusAddress,
        FindInPage,
        FindNext,
        FindPrevious,
        SearchTabs,
        CopyPageUrl,
        CopyPageMarkdown,
        CopySpaceTabsMarkdown,
        CopyTabGroups,
        CutText,
        CopyText,
        PasteText,
        SelectAllText,
        GoBack,
        GoForward,
        ReloadPage,
        ZoomIn,
        ZoomOut,
        ResetZoom,
        TogglePictureInPicture,
        ReturnToVideoTab,
        PasteAndGo,
        OpenPageInNewTab,
        ToggleTabPin,
        ToggleTabMute,
        MoveTabToWindow,
        CloseWindow,
        ToggleSplitView,
        ReturnToPinnedAddress,
        NewTab,
        CloseTab,
        CloseOtherUnpinnedTabs,
        ReopenTab,
        ArchiveTab,
        MoveTabUp,
        MoveTabDown,
        NextTab,
        PreviousTab,
        OpenHistory,
        OpenDownloads,
        ToggleTerminalView,
        ToggleTerminalText,
        OpenTabHistory,
        OpenBookmarks,
        BookmarkCurrentPage,
        ToggleBookmarkBar,
        OpenAbout,
        CheckForUpdates,
        OpenSettings,
        NewSpace,
        NewPrivateSpace,
        NextSpace,
        PreviousSpace,
        ToggleSidebar,
        ToggleFocusMode
    ]
);

#[derive(Action, Clone, PartialEq)]
#[action(namespace = watra, no_json)]
struct SelectTabNumber {
    number: usize,
}

/// An unavailable session store must never reuse another run's cookies.
fn ephemeral_profile_cache_path() -> PathBuf {
    let path = std::env::temp_dir().join(format!("watra-cef-{}", Uuid::new_v4()));
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true).mode(0o700);
    builder
        .create(&path)
        .expect("Failed to create an isolated temporary CEF profile");
    diagnostics::event("session.ephemeral_profile.created");
    path
}

fn startup_profile(
    stored_session: io::Result<(SessionStore, SavedSession)>,
) -> (Option<SessionStore>, SavedSession, PathBuf) {
    match stored_session {
        Ok((store, saved)) => match store.profile_cache_path(&saved.profile_id) {
            Ok(profile) => return (Some(store), saved, profile),
            Err(error) => diagnostics::event(&format!("session.profile.unavailable={error}")),
        },
        Err(error) => diagnostics::event(&format!("session.restore.failed={error}")),
    }
    (None, SavedSession::fresh(), ephemeral_profile_cache_path())
}

fn copy_browser_text(cx: &mut App, text: impl FnOnce(&BrowserShell) -> Option<String> + 'static) {
    cx.defer(move |cx| {
        let Some(browser) = front_browser_window(cx) else {
            return;
        };
        let _ = browser.update(cx, |shell, _, cx| {
            if let Some(text) = text(shell) {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
            }
        });
    });
}

enum FrontWindow {
    Managed(AnyWindowHandle),
    Native(Retained<NSWindow>),
}

fn front_window(cx: &mut App) -> Option<FrontWindow> {
    // AppKit's stack includes CEF popups and sheets, which GPUI does not manage.
    let front = front_native_window()?;
    let number = front.windowNumber();
    for handle in cx.windows() {
        let matches_front = cx
            .update_window(handle, |_, window, _| {
                native_window(window).is_some_and(|window| window.windowNumber() == number)
            })
            .unwrap_or(false);
        if matches_front {
            return Some(FrontWindow::Managed(handle));
        }
    }
    Some(FrontWindow::Native(front))
}

fn front_browser_window(cx: &mut App) -> Option<WindowHandle<BrowserShell>> {
    let FrontWindow::Managed(window) = front_window(cx)? else {
        return None;
    };
    window.downcast::<BrowserShell>()
}

fn update_front_browser(cx: &mut App, command: impl FnOnce(&mut BrowserShell, &Window) + 'static) {
    // Menu dispatch can temporarily own the current window.
    cx.defer(move |cx| {
        let Some(browser) = front_browser_window(cx) else {
            return;
        };
        let _ = browser.update(cx, |shell, window, cx| {
            shell.activate_focused_split_pane(window);
            command(shell, window);
            cx.notify();
        });
    });
}

fn paste_and_go(cx: &mut App) {
    cx.defer(move |cx| {
        let Some(browser) = front_browser_window(cx) else {
            return;
        };
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            return;
        };
        let _ = browser.update(cx, |shell, window, cx| {
            let Some(destination) = navigation_target(&text, shell.search_engine()) else {
                return;
            };
            let url = destination.into_url();
            shell.dismiss_address_editor();
            shell.navigate_from_address(url.as_str(), window);
            shell.sync_renderer_layout(window);
            cx.notify();
        });
    });
}

fn open_history(cx: &mut App, browser: WindowHandle<BrowserShell>, scope: history::Scope) {
    cx.defer(move |cx| {
        if matches!(front_window(cx), Some(FrontWindow::Managed(_))) {
            history::open(browser, scope, cx);
        }
    });
}

fn open_bookmarks(cx: &mut App, store: Option<Rc<BookmarkStore>>, add_current: bool) {
    cx.defer(move |cx| {
        if let Some(browser) = front_browser_window(cx)
            && browser
                .read_with(cx, |shell, _| !shell.is_private())
                .unwrap_or(false)
        {
            bookmarks::open(browser, store, add_current, cx);
        }
    });
}

pub(crate) fn run() {
    let development_profile = std::env::args_os()
        .skip(1)
        .take_while(|arg| arg != "--")
        .any(|arg| arg == "--watra-dev-profile");
    let development_directory = if development_profile {
        std::env::var_os("WATRA_DEV_PROFILE_DIR").map(PathBuf::from)
    } else {
        None
    };
    if development_directory.is_some() && !cfg!(debug_assertions) {
        eprintln!("WATRA_DEV_PROFILE_DIR requires a debug build");
        return;
    }
    if development_directory
        .as_ref()
        .is_some_and(|path| !path.is_absolute())
    {
        eprintln!("WATRA_DEV_PROFILE_DIR must be an absolute path");
        return;
    }
    let background = match super::fixture::enabled(
        std::env::var_os("WATRA_BACKGROUND_FIXTURE").is_some(),
        cfg!(debug_assertions),
        development_directory.is_some(),
    ) {
        Ok(enabled) => enabled,
        Err(message) => {
            eprintln!("{message}");
            return;
        }
    };
    let development_directory = development_directory.map(|path| path.join("Development"));
    let stored_session = if development_profile {
        SessionStore::open_development(development_directory.as_deref())
    } else {
        SessionStore::open()
    };
    if development_directory.is_some()
        && let Err(error) = &stored_session
    {
        eprintln!("Isolated development profile unavailable: {error}");
        return;
    }
    match diagnostics::initialize(development_directory.as_ref().map(|path| path.join("Logs"))) {
        Ok(path) => diagnostics::event(&format!("application.start log={}", path.display())),
        Err(error) => eprintln!("Failed to initialize Watra diagnostics: {error}"),
    }
    if development_profile {
        diagnostics::event("session.development_profile");
    }
    if let Err(error) = &stored_session
        && error.kind() == io::ErrorKind::WouldBlock
    {
        diagnostics::event("session.profile.already_open");
        eprintln!("{error}");
        return;
    }
    let localization = Localization::from_system();
    diagnostics::event(&format!("localization.selected={}", localization.locale()));
    diagnostics::event("cef.loader.begin");
    let loader = cef::library_loader::LibraryLoader::new(&std::env::current_exe().unwrap(), false);
    assert!(loader.load(), "Failed to load CEF framework");
    diagnostics::event("cef.loader.loaded");
    cef::api_hash(cef::sys::CEF_API_VERSION_LAST, 0);
    cef_application::install(background);
    if background && !super::fixture::activation_disabled() {
        eprintln!("Cannot prohibit fixture activation before GPUI launch");
        return;
    }
    let application = Application::new();
    let mut links = super::external_links::ExternalLinks::default();
    if !background {
        links.register(&application);
    }
    application.run(move |cx: &mut App| {
        let commands = background.then(super::fixture::start);
        // AppKit captures each menu item's key equivalent when GPUI creates the menu.
        cx.bind_keys([
            KeyBinding::new("cmd-q", Quit, None),
            KeyBinding::new("cmd-,", OpenSettings, None),
            KeyBinding::new("cmd-f", FindInPage, None),
            KeyBinding::new("cmd-g", FindNext, None),
            KeyBinding::new("cmd-shift-g", FindPrevious, None),
            KeyBinding::new("cmd-l", FocusAddress, None),
            KeyBinding::new("cmd-s", ToggleSidebar, None),
            KeyBinding::new("cmd-shift-f", ToggleFocusMode, None),
            KeyBinding::new("cmd-shift-w", CloseWindow, None),
            KeyBinding::new("cmd-n", MoveTabToWindow, None),
            KeyBinding::new("cmd-w", CloseTab, None),
            KeyBinding::new("cmd-t", NewTab, None),
            KeyBinding::new("cmd-alt-n", NewSpace, None),
            KeyBinding::new("cmd-shift-n", NewPrivateSpace, None),
            KeyBinding::new("cmd-shift-t", ReopenTab, None),
            KeyBinding::new("cmd-y", OpenHistory, None),
            KeyBinding::new("cmd-d", BookmarkCurrentPage, None),
            KeyBinding::new("cmd-shift-b", OpenBookmarks, None),
            KeyBinding::new("cmd-alt-b", ToggleBookmarkBar, None),
            KeyBinding::new("cmd-shift-j", OpenDownloads, None),
            KeyBinding::new("cmd-alt-t", ToggleTerminalView, None),
            KeyBinding::new("cmd-alt-shift-t", ToggleTerminalText, None),
            KeyBinding::new("cmd-shift-y", OpenTabHistory, None),
            KeyBinding::new("cmd-shift-a", SearchTabs, None),
            KeyBinding::new("cmd-shift-c", CopyPageUrl, None),
            KeyBinding::new("cmd-alt-shift-c", CopyPageMarkdown, None),
            KeyBinding::new("cmd-x", CutText, Some("Editor")),
            KeyBinding::new("cmd-c", CopyText, Some("Editor")),
            KeyBinding::new("cmd-v", PasteText, Some("Editor")),
            KeyBinding::new("cmd-a", SelectAllText, Some("Editor")),
            KeyBinding::new("cmd-[", GoBack, None),
            KeyBinding::new("cmd-]", GoForward, None),
            KeyBinding::new("cmd-r", ReloadPage, None),
            KeyBinding::new("cmd-=", ZoomIn, None),
            KeyBinding::new("cmd-+", ZoomIn, None),
            KeyBinding::new("cmd--", ZoomOut, None),
            KeyBinding::new("cmd-0", ResetZoom, None),
            KeyBinding::new("cmd-shift-d", ToggleTabPin, None),
            KeyBinding::new("cmd-shift-m", ToggleTabMute, None),
            KeyBinding::new("cmd-alt-r", ReturnToPinnedAddress, None),
            KeyBinding::new("cmd-alt-Up", MoveTabUp, None),
            KeyBinding::new("cmd-alt-Down", MoveTabDown, None),
        ]);
        let mut watra_menu = Menu {
            name: "Watra".into(),
            items: vec![
                MenuItem::action(localization.text("menu-about"), OpenAbout),
                MenuItem::separator(),
                MenuItem::action(
                    localization.text("settings-shortcut-settings"),
                    OpenSettings,
                ),
                MenuItem::action(localization.text("new-tab"), NewTab),
                MenuItem::action(localization.text("new-space"), NewSpace),
                MenuItem::action(localization.text("new-private-space"), NewPrivateSpace),
                MenuItem::action(localization.text("address-menu-open"), FocusAddress),
                MenuItem::action(localization.text("address-tab-search"), SearchTabs),
                MenuItem::action(localization.text("menu-copy-page-url"), CopyPageUrl),
                MenuItem::action(
                    localization.text("menu-copy-page-markdown"),
                    CopyPageMarkdown,
                ),
                MenuItem::action(
                    localization.text("menu-copy-space-tabs-markdown"),
                    CopySpaceTabsMarkdown,
                ),
                MenuItem::action(localization.text("menu-copy-tab-groups"), CopyTabGroups),
                MenuItem::action(localization.text("toggle-tab-pin"), ToggleTabPin),
                MenuItem::action(localization.text("menu-toggle-tab-mute"), ToggleTabMute),
                MenuItem::action(
                    localization.text("return-to-pinned-address"),
                    ReturnToPinnedAddress,
                ),
                MenuItem::action(localization.text("sidebar-toggle"), ToggleSidebar),
                MenuItem::action(localization.text("toggle-focus-mode"), ToggleFocusMode),
                MenuItem::action(localization.text("history-menu-open"), OpenHistory),
                MenuItem::action(localization.text("downloads-title"), OpenDownloads),
                MenuItem::action(localization.text("menu-terminal-view"), ToggleTerminalView),
                MenuItem::action(localization.text("menu-terminal-text"), ToggleTerminalText),
                MenuItem::action(localization.text("history-menu-open-tab"), OpenTabHistory),
                MenuItem::action(localization.text("menu-close"), CloseTab),
                MenuItem::action(localization.text("menu-close-window"), CloseWindow),
                MenuItem::action(
                    localization.text("menu-close-other-unpinned-tabs"),
                    CloseOtherUnpinnedTabs,
                ),
                MenuItem::action(localization.text("menu-reopen-tab"), ReopenTab),
                MenuItem::action(localization.text("tab-archive-action"), ArchiveTab),
                MenuItem::action(localization.text("menu-move-tab-up"), MoveTabUp),
                MenuItem::action(localization.text("menu-move-tab-down"), MoveTabDown),
                MenuItem::action(localization.text("menu-quit"), Quit),
            ],
        };
        if !development_profile
            && let Some(updater) =
                super::updater::Updater::start(&localization.text("update-button"))
        {
            watra_menu.items.insert(
                1,
                MenuItem::action(localization.text("menu-updates"), CheckForUpdates),
            );
            cx.set_global(updater);
            cx.on_action(|_: &CheckForUpdates, cx| cx.global::<super::updater::Updater>().check());
        }
        // AppKit sends these editing commands to the focused native text control.
        let edit_menu = Menu {
            name: localization.text("menu-edit").into(),
            items: vec![
                MenuItem::os_action(localization.text("menu-edit-cut"), CutText, OsAction::Cut),
                MenuItem::os_action(
                    localization.text("menu-edit-copy"),
                    CopyText,
                    OsAction::Copy,
                ),
                MenuItem::os_action(
                    localization.text("menu-edit-paste"),
                    PasteText,
                    OsAction::Paste,
                ),
                MenuItem::os_action(
                    localization.text("menu-edit-select-all"),
                    SelectAllText,
                    OsAction::SelectAll,
                ),
                MenuItem::separator(),
                MenuItem::action(localization.text("find-in-page"), FindInPage),
                MenuItem::action(localization.text("find-next"), FindNext),
                MenuItem::action(localization.text("find-previous"), FindPrevious),
            ],
        };
        let navigation_menu = Menu {
            name: localization.text("menu-navigation").into(),
            items: vec![
                MenuItem::action(localization.text("toolbar-back"), GoBack),
                MenuItem::action(localization.text("toolbar-forward"), GoForward),
                MenuItem::action(localization.text("toolbar-reload"), ReloadPage),
                MenuItem::separator(),
                MenuItem::action(localization.text("zoom-in"), ZoomIn),
                MenuItem::action(localization.text("zoom-out"), ZoomOut),
                MenuItem::action(localization.text("zoom-reset"), ResetZoom),
                MenuItem::separator(),
                MenuItem::action(
                    localization.text("menu-picture-in-picture"),
                    TogglePictureInPicture,
                ),
                MenuItem::action(
                    localization.text("menu-return-to-video-tab"),
                    ReturnToVideoTab,
                ),
                MenuItem::action(
                    localization.text("menu-open-page-in-new-tab"),
                    OpenPageInNewTab,
                ),
                MenuItem::separator(),
                MenuItem::action(localization.text("menu-paste-and-go"), PasteAndGo),
                MenuItem::separator(),
                MenuItem::action(localization.text("menu-move-tab-window"), MoveTabToWindow),
                MenuItem::action(localization.text("menu-toggle-split-view"), ToggleSplitView),
            ],
        };
        let bookmarks_menu = Menu {
            name: localization.text("bookmarks-title").into(),
            items: vec![
                MenuItem::action(localization.text("bookmarks-add-page"), BookmarkCurrentPage),
                MenuItem::action(localization.text("bookmarks-menu-open"), OpenBookmarks),
                MenuItem::action(localization.text("bookmarks-bar-toggle"), ToggleBookmarkBar),
            ],
        };
        cx.set_menus(vec![watra_menu, edit_menu, navigation_menu, bookmarks_menu]);
        let args = cef::args::Args::new();
        // GPUI owns the event loop; CEF is pumped on the same main thread.
        let (session_store, saved_session, profile) = startup_profile(stored_session);
        let ephemeral_profile = session_store.is_none().then(|| profile.clone());
        let profile_directory = session_store.as_ref().and_then(|store| {
            match store.profile_directory(&saved_session.profile_id) {
                Ok(directory) => Some(directory),
                Err(error) => {
                    diagnostics::event(&format!("session.database_directory.failed={error}"));
                    None
                }
            }
        });
        let history_store =
            profile_directory.as_ref().and_then(|directory| {
                match HistoryStore::open(&directory.join("history.sqlite3")) {
                    Ok(history) => Some(Rc::new(history)),
                    Err(error) => {
                        diagnostics::event(&format!("history.open.failed={error}"));
                        None
                    }
                }
            });
        let bookmark_store = profile_directory.as_ref().and_then(|directory| {
            match BookmarkStore::open(
                &directory.join("bookmarks.sqlite3"),
                &saved_session.profile_id,
            ) {
                Ok(bookmarks) => Some(Rc::new(bookmarks)),
                Err(error) => {
                    diagnostics::event(&format!("bookmarks.open.failed={error}"));
                    None
                }
            }
        });
        let session_store = session_store.map(|store| Arc::new(SessionPersistence::new(store)));
        let settings = cef::Settings {
            external_message_pump: 1,
            root_cache_path: cef::CefString::from(profile.to_str().unwrap()),
            ..Default::default()
        };
        let pump_schedule = cef_pump::PumpSchedule::new();
        let mut cef_app = cef_pump::application(
            pump_schedule.clone(),
            development_profile,
            session_store.is_some(),
        );
        assert_eq!(
            cef::initialize(
                Some(args.as_main_args()),
                Some(&settings),
                Some(&mut cef_app),
                std::ptr::null_mut()
            ),
            1
        );
        diagnostics::event("cef.runtime.initialized");
        let quitting = Rc::new(Cell::new(false));
        let runtime_stopped = Rc::new(Cell::new(false));
        let cef_pump =
            cef_pump::CefPump::new(runtime_stopped.clone(), quitting.clone(), pump_schedule);
        let bounds = Bounds::centered(None, size(px(1100.), px(760.)), cx);
        let runtime_browsers = Rc::new(RefCell::new(Vec::new()));
        let browser_tracker = Rc::new(if background {
            BrowserTracker::with_hidden_popups()
        } else {
            BrowserTracker::default()
        });
        let navigation_core = Rc::new(RefCell::new(None));
        let shell_core = navigation_core.clone();
        let address_editing = Rc::new(Cell::new(false));
        let pending_address_action = Rc::new(RefCell::new(None));
        let favicons = Rc::new(RefCell::new(std::collections::HashMap::new()));
        let favicon_revision = Rc::new(Cell::new(0));
        let tab_events: TabEventQueue = Rc::new(RefCell::new(Vec::new()));
        let address_labels = AddressLabels {
            placeholder: localization.text("address-placeholder"),
            engine: saved_session.search_engine,
            search: localization.text("address-search"),
            open: localization.text("address-open"),
            dismiss: localization.text("address-dismiss"),
            switch_tab: localization.text("address-switch-tab"),
            reopen_tab: localization.text("address-reopen-tab"),
            history_result: localization.text("address-history-result"),
            tab_search: localization.text("address-tab-search"),
            no_tabs: localization.text("address-no-tabs"),
        };
        let renderer = Box::new(CefRendererHost::new(CefRendererDependencies {
            runtime_browsers: runtime_browsers.clone(),
            browser_tracker: browser_tracker.clone(),
            pending_address_action: pending_address_action.clone(),
            address_editing: address_editing.clone(),
            favicons: favicons.clone(),
            favicon_revision: favicon_revision.clone(),
            address_labels,
            find_labels: super::native_find::FindLabels {
                placeholder: localization.text("find-placeholder"),
                count: localization.text("find-count"),
                previous: localization.text("find-previous"),
                next: localization.text("find-next"),
                close: localization.text("find-close"),
            },
            link_menu_labels: watra_engine_cef::LinkMenuLabels {
                background: localization.text("menu-open-link-in-background"),
                peek: localization.text("menu-peek-at-link"),
                inspect: localization.text("inspect-element"),
            },
            terminal_view_label: localization.text("menu-terminal-view"),
            tab_events: tab_events.clone(),
            profile_cache_root: session_store.as_ref().map(|_| profile.clone()),
        }));
        let title = if session_store.is_none() {
            format!("Watra — {}", localization.text("session-temporary"))
        } else {
            "Watra".to_owned()
        };
        let window_localization = localization;
        let profile_for_window = BrowserProfile {
            session: saved_session.clone(),
            store: session_store.clone(),
            history: history_store.clone(),
            bookmarks: bookmark_store.clone(),
        };
        let browser_window = cx
            .open_window(
                WindowOptions {
                    show: !background,
                    focus: !background,
                    // Extend content into the titlebar while keeping native window controls.
                    titlebar: Some(TitlebarOptions {
                        title: Some(title.into()),
                        appears_transparent: true,
                        traffic_light_position: Some(point(
                            px(TRAFFIC_LIGHT_LEFT),
                            px(TRAFFIC_LIGHT_TOP),
                        )),
                    }),
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    // Keep the address field and browser viewport usable at the smallest size.
                    window_min_size: Some(size(px(760.), px(460.))),
                    ..Default::default()
                },
                |window, cx| {
                    let shell = cx.new(|_| {
                        BrowserShell::new(
                            renderer,
                            shell_core,
                            AddressInteraction {
                                editing: address_editing,
                                pending_action: pending_address_action,
                            },
                            favicons,
                            favicon_revision,
                            window_localization,
                            profile_for_window,
                        )
                    });
                    shell.update(cx, |shell, _| shell.update_chrome_tone(window));
                    let weak_shell = shell.downgrade();
                    window
                        .observe_window_appearance(move |window, cx| {
                            let _ = weak_shell.update(cx, |shell, cx| {
                                if shell.update_chrome_tone(window) {
                                    cx.notify();
                                }
                            });
                        })
                        .detach();
                    shell
                },
            )
            .expect("Failed to create Watra window");
        if background {
            super::fixture::require_hidden();
        }
        if !background && let Some(frame) = saved_session.main_frame {
            let _ = browser_window.update(cx, |_, window, _| {
                if let Some(main) = native_window(window) {
                    super::tab_window::restore(&main, frame);
                }
            });
        }
        diagnostics::event("window.created");
        let checkpoint_requested = Rc::new(Cell::new(false));
        let tab_event_tracker = history::start_event_tracking(
            cx,
            browser_window,
            tab_events,
            history_store.clone(),
            &saved_session,
            quitting.clone(),
            checkpoint_requested.clone(),
        );
        // A new space's first CEF browser waits for its request context to
        // initialize; retry without blocking GPUI's event loop.
        let close_requested = Rc::new(Cell::new(false));
        let close_main = close_requested.clone();
        let renderer_retry_requested = quitting.clone();
        cx.spawn(async move |cx| {
            loop {
                gpui::Timer::after(std::time::Duration::from_millis(50)).await;
                if background {
                    super::fixture::require_hidden();
                }
                if renderer_retry_requested.get()
                    || browser_window
                        .update(cx, |shell, window, cx| {
                            if close_main.replace(false) && !shell.hide_main_if_detached(window) {
                                renderer_retry_requested.set(true);
                                return;
                            }
                            if background && browser_shell::sync_page(shell, window) {
                                cx.notify();
                            }
                            if let Some(command) =
                                commands.as_ref().and_then(|rx| rx.try_recv().ok())
                            {
                                command.apply(shell, window, &renderer_retry_requested);
                                cx.notify();
                            }
                            let renderer_ready = shell.retry_pending_renderer(window);
                            let surfaces_changed = shell.poll_native_surfaces(window);
                            if links.poll(shell, window) {
                                cx.notify();
                            }
                            let media_changed = shell.poll_media();
                            let data_changed = shell.poll_site_data();
                            if background && data_changed {
                                let data = shell.site_overview();
                                let offline =
                                    data.sites.values().filter(|site| site.offline).count();
                                let cookies: usize =
                                    data.sites.values().map(|site| site.cookies).sum();
                                diagnostics::event(&format!(
                                    "fixture.sites offline={offline} cookies={cookies}"
                                ));
                            }
                            if data_changed
                                || renderer_ready
                                || surfaces_changed
                                || media_changed
                                || shell.chrome_backdrop_needs_refresh()
                            {
                                cx.notify();
                            }
                        })
                        .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        if let Some(store) = session_store.clone() {
            let stop_saving = quitting.clone();
            cx.spawn(async move |cx| {
                let mut next_periodic = Instant::now() + SESSION_SAVE_INTERVAL;
                let mut next_navigation = Instant::now();
                loop {
                    gpui::Timer::after(Duration::from_millis(50)).await;
                    if stop_saving.get() {
                        break;
                    }
                    let now = Instant::now();
                    let periodic = now >= next_periodic;
                    let navigation = now >= next_navigation && checkpoint_requested.replace(false);
                    if !periodic && !navigation {
                        continue;
                    }
                    if periodic {
                        next_periodic = now + SESSION_SAVE_INTERVAL;
                    }
                    if navigation {
                        next_navigation = now + SESSION_SAVE_INTERVAL;
                    }
                    let revision = store.revision();
                    let Ok(session) = browser_window.update(cx, |shell, window, cx| {
                        if !background && let Some(main) = native_window(window) {
                            shell.main_frame = Some(super::tab_window::capture(&main));
                        }
                        if periodic && shell.sample_session_state() {
                            cx.notify();
                        }
                        shell.saved_session()
                    }) else {
                        break;
                    };
                    let persistence = store.clone();
                    // Await completion so at most one passive snapshot is in flight.
                    let result = cx
                        .background_spawn(async move { persistence.checkpoint(revision, session) })
                        .await;
                    if stop_saving.get() {
                        break;
                    }
                    // A foreground write can supersede this result before it reaches the UI.
                    if store.revision() != revision {
                        continue;
                    }
                    let Ok(changed) = browser_window.update(cx, |shell, _, cx| {
                        let changed = shell.set_session_checkpoint_failed(result.is_err());
                        if changed {
                            cx.notify();
                        }
                        changed
                    }) else {
                        break;
                    };
                    if changed {
                        match result {
                            Ok(()) => diagnostics::event("session.save.recovered"),
                            Err(error) => {
                                diagnostics::event(&format!("session.save.failed={error}"))
                            }
                        }
                    }
                }
            })
            .detach();
        }
        cx.bind_keys([
            KeyBinding::new("ctrl-tab", NextTab, None),
            KeyBinding::new("ctrl-shift-tab", PreviousTab, None),
            KeyBinding::new("cmd-alt-Right", NextSpace, None),
            KeyBinding::new("cmd-alt-Left", PreviousSpace, None),
        ]);
        cx.bind_keys((1..=9).map(|number| {
            KeyBinding::new(&format!("cmd-{number}"), SelectTabNumber { number }, None)
        }));
        cx.on_action(move |_: &OpenAbout, cx| {
            cx.defer(move |cx| settings::open_about(browser_window, cx));
        });
        cx.on_action(move |_: &OpenSettings, cx| {
            cx.defer(move |cx| settings::open(browser_window, cx));
        });
        cx.on_action(move |_: &OpenDownloads, cx| {
            cx.defer(move |cx| {
                if front_browser_window(cx) == Some(browser_window) {
                    crate::downloads::open(browser_window, cx);
                }
            });
        });
        cx.on_action(|_: &ToggleTerminalView, cx| {
            update_front_browser(cx, |shell, _| {
                shell.toggle_terminal_view(TerminalPresentation::Ascii)
            });
        });
        cx.on_action(|_: &ToggleTerminalText, cx| {
            update_front_browser(cx, |shell, _| {
                shell.toggle_terminal_view(TerminalPresentation::Text)
            });
        });
        cx.on_action(move |_: &OpenHistory, cx| {
            open_history(cx, browser_window, history::Scope::Space);
        });
        cx.on_action(move |_: &OpenTabHistory, cx| {
            open_history(cx, browser_window, history::Scope::ActiveTab);
        });
        let manage_bookmarks = bookmark_store.clone();
        cx.on_action(move |_: &OpenBookmarks, cx| {
            open_bookmarks(cx, manage_bookmarks.clone(), false);
        });
        cx.on_action(move |_: &BookmarkCurrentPage, cx| {
            open_bookmarks(cx, bookmark_store.clone(), true);
        });
        cx.on_action(|_: &ToggleBookmarkBar, cx| {
            update_front_browser(cx, BrowserShell::toggle_bookmark_bar);
        });
        cx.on_action(|_: &GoBack, cx| update_front_browser(cx, |shell, _| shell.go_back()));
        cx.on_action(|_: &GoForward, cx| update_front_browser(cx, |shell, _| shell.go_forward()));
        use crate::renderer_host::PageZoom;
        cx.on_action(|_: &ZoomIn, cx| {
            update_front_browser(cx, |shell, _| shell.zoom_page(PageZoom::In))
        });
        cx.on_action(|_: &ZoomOut, cx| {
            update_front_browser(cx, |shell, _| shell.zoom_page(PageZoom::Out))
        });
        cx.on_action(|_: &ResetZoom, cx| {
            update_front_browser(cx, |shell, _| shell.zoom_page(PageZoom::Reset))
        });
        cx.on_action(|_: &ReloadPage, cx| update_front_browser(cx, |shell, _| shell.reload_page()));
        cx.on_action(move |_: &TogglePictureInPicture, cx| {
            cx.defer(move |cx| match front_window(cx) {
                Some(FrontWindow::Managed(handle)) => {
                    if let Some(browser) = handle.downcast::<BrowserShell>() {
                        let _ = browser.update(cx, |shell, window, _| {
                            shell.toggle_picture_in_picture(window)
                        });
                    }
                }
                Some(FrontWindow::Native(_)) => {
                    let _ =
                        browser_window.update(cx, |shell, _, _| shell.close_picture_in_picture());
                }
                None => {}
            });
        });
        // The floating player can own AppKit focus while the source stays in this browser window.
        cx.on_action(move |_: &ReturnToVideoTab, cx| {
            cx.defer(move |cx| {
                let _ = browser_window.update(cx, |shell, window, cx| {
                    if shell.return_to_picture_in_picture_source(window) {
                        window.activate_window();
                    }
                    cx.notify();
                });
            });
        });
        cx.on_action(|_: &PasteAndGo, cx| paste_and_go(cx));
        cx.on_action(|_: &OpenPageInNewTab, cx| {
            update_front_browser(cx, BrowserShell::open_current_page_in_new_tab)
        });
        cx.on_action(|_: &MoveTabUp, cx| {
            update_front_browser(cx, |shell, _| shell.move_active_tab(TabMoveDirection::Up))
        });
        cx.on_action(|_: &MoveTabDown, cx| {
            update_front_browser(cx, |shell, _| shell.move_active_tab(TabMoveDirection::Down))
        });
        cx.on_action(|_: &FocusAddress, cx| {
            update_front_browser(cx, |shell, _| shell.focus_address())
        });
        cx.on_action(|_: &FindInPage, cx| update_front_browser(cx, BrowserShell::focus_find));
        cx.on_action(|_: &FindNext, cx| update_front_browser(cx, |shell, _| shell.step_find(true)));
        cx.on_action(|_: &FindPrevious, cx| {
            update_front_browser(cx, |shell, _| shell.step_find(false))
        });
        cx.on_action(|_: &SearchTabs, cx| {
            update_front_browser(cx, |shell, _| shell.focus_tab_search())
        });
        cx.on_action(|_: &CopyPageUrl, cx| {
            copy_browser_text(cx, |shell| shell.page_link(LinkFormat::Url));
        });
        cx.on_action(|_: &CopyPageMarkdown, cx| {
            copy_browser_text(cx, |shell| shell.page_link(LinkFormat::Markdown));
        });
        cx.on_action(|_: &CopySpaceTabsMarkdown, cx| {
            copy_browser_text(cx, BrowserShell::space_tab_links);
        });
        cx.on_action(|_: &CopyTabGroups, cx| {
            copy_browser_text(cx, BrowserShell::tab_groups_markdown);
        });
        cx.on_action(|_: &ToggleTabPin, cx| {
            update_front_browser(cx, |shell, _| shell.toggle_active_tab_pin())
        });
        cx.on_action(|_: &ToggleTabMute, cx| {
            update_front_browser(cx, |shell, _| {
                shell.toggle_active_tab_audio();
            });
        });
        cx.on_action(|_: &ReturnToPinnedAddress, cx| {
            update_front_browser(cx, BrowserShell::return_to_pinned_address)
        });
        cx.on_action(|_: &ToggleSidebar, cx| {
            update_front_browser(cx, |shell, _| shell.set_sidebar_open(!shell.sidebar_open()))
        });
        cx.on_action(|_: &ToggleFocusMode, cx| {
            update_front_browser(cx, BrowserShell::toggle_focus_mode)
        });
        cx.on_action(|_: &NewTab, cx| update_front_browser(cx, BrowserShell::create_tab));
        cx.on_action(|_: &NewPrivateSpace, cx| {
            update_front_browser(cx, BrowserShell::create_private_space)
        });
        cx.on_action(|_: &NewSpace, cx| update_front_browser(cx, BrowserShell::create_space));
        cx.on_action(|_: &NextSpace, cx| {
            update_front_browser(cx, |shell, window| shell.switch_space_relative(1, window))
        });
        cx.on_action(|_: &PreviousSpace, cx| {
            update_front_browser(cx, |shell, window| shell.switch_space_relative(-1, window))
        });
        let menu_close = close_requested.clone();
        cx.on_action(move |_: &CloseWindow, cx| {
            let request = menu_close.clone();
            cx.defer(move |cx| match front_window(cx) {
                Some(FrontWindow::Managed(front)) if front.downcast::<BrowserShell>().is_some() => {
                    // performClose would synchronously re-enter GPUI's should-close handler.
                    request.set(true);
                }
                Some(FrontWindow::Managed(front)) => {
                    let _ = cx.update_window(front, |_, window, _| window.remove_window());
                }
                Some(FrontWindow::Native(front)) => front.performClose(None),
                None => {}
            });
        });
        cx.on_action(|_: &CloseTab, cx| {
            cx.defer(move |cx| match front_window(cx) {
                Some(FrontWindow::Managed(front)) => {
                    if let Some(browser) = front.downcast::<BrowserShell>() {
                        let _ = browser.update(cx, |shell, window, cx| {
                            if !shell.dismiss_peek() {
                                shell.close_tab(shell.active_tab, window);
                            }
                            cx.notify();
                        });
                    } else {
                        let _ = cx.update_window(front, |_, window, _| window.remove_window());
                    }
                }
                Some(FrontWindow::Native(front)) => front.performClose(None),
                None => {}
            });
        });
        cx.on_action(|_: &MoveTabToWindow, cx| {
            update_front_browser(cx, BrowserShell::move_tab_to_window)
        });
        cx.on_action(|_: &ToggleSplitView, cx| {
            update_front_browser(cx, BrowserShell::toggle_split_view)
        });
        cx.on_action(|_: &ArchiveTab, cx| {
            update_front_browser(cx, BrowserShell::archive_active_tab)
        });
        cx.on_action(|_: &ReopenTab, cx| {
            update_front_browser(cx, BrowserShell::reopen_last_closed_tab)
        });
        cx.on_action(|_: &CloseOtherUnpinnedTabs, cx| {
            update_front_browser(cx, |shell, _| shell.close_other_unpinned_tabs())
        });
        cx.on_action(|_: &NextTab, cx| {
            update_front_browser(cx, |shell, window| shell.switch_tab_relative(1, window))
        });
        cx.on_action(|_: &PreviousTab, cx| {
            update_front_browser(cx, |shell, window| shell.switch_tab_relative(-1, window))
        });
        cx.on_action(|action: &SelectTabNumber, cx| {
            let number = action.number;
            update_front_browser(cx, move |shell, window| {
                shell.activate_tab_number(number, window)
            });
        });
        let quit_requested = quitting.clone();
        cx.on_action(move |_: &Quit, _| quit_requested.set(true));

        let _ = browser_window.update(cx, |_, window, cx| {
            window.on_window_should_close(cx, move |_, _| {
                // A native close may arrive while GPUI owns this window; only signal here.
                close_requested.set(true);
                false
            });
        });
        let shutdown_requested = quitting.clone();
        let shutdown_store = session_store;
        cx.spawn(async move |cx| {
            while !shutdown_requested.get() {
                gpui::Timer::after(std::time::Duration::from_millis(10)).await;
            }
            diagnostics::event("shutdown.begin");
            // Close Settings while its browser and the CEF event loop are still live.
            if let Ok(Some(settings)) =
                browser_window.update(cx, |shell, _, _| shell.settings_window.take())
            {
                let _ = settings.update(cx, |_, window, _| window.remove_window());
            }
            if shutdown_store.is_some() {
                let _ = browser_window.read_with(cx, |shell, _| shell.sample_page_scroll());
                // Give CEF time to answer without delaying quit indefinitely if a page is stuck.
                let deadline = Instant::now() + SHUTDOWN_SCROLL_TIMEOUT;
                while Instant::now() < deadline
                    && browser_window
                        .read_with(cx, |shell, _| shell.page_scroll_pending())
                        .unwrap_or(false)
                {
                    gpui::Timer::after(Duration::from_millis(10)).await;
                }
            }
            let mut clears = Vec::new();
            let _ = browser_window.update(cx, |shell, window, cx| {
                clears = shell.take_space_clears();
                // Capture completed loads and titles before releasing their tab identities.
                tab_event_tracker
                    .borrow_mut()
                    .drain(shell, window, cx, true);
                if !background && let Some(main) = native_window(window) {
                    shell.main_frame = Some(super::tab_window::capture(&main));
                }
                if let Some(store) = &shutdown_store
                    && let Err(error) = store.write_now(|store| store.save(shell.saved_session()))
                {
                    diagnostics::event(&format!("session.shutdown_save.failed={error}"));
                }
                shell.detach_sessions_for_shutdown();
            });
            diagnostics::event("shutdown.sessions.detached");
            let browsers = runtime_browsers.borrow_mut().drain(..).collect::<Vec<_>>();
            diagnostics::event(&format!("shutdown.browsers.closing={}", browsers.len()));
            for browser in browsers {
                close_embedded_browser(&browser);
            }
            // Keep pumping until tabs and auxiliary windows have reported their close callbacks.
            let mut wait_ticks = 0usize;
            loop {
                let (created, closed) = browser_tracker.counts();
                if closed == created {
                    break;
                }
                if wait_ticks.is_multiple_of(500) {
                    diagnostics::event(&format!(
                        "shutdown.browsers.waiting closed={closed} created={created}"
                    ));
                }
                gpui::Timer::after(std::time::Duration::from_millis(10)).await;
                wait_ticks += 1;
            }
            diagnostics::event("shutdown.browsers.closed");
            runtime_stopped.set(true);
            cef_pump.stop();
            cef::shutdown();
            diagnostics::event("shutdown.cef.stopped");
            for clear in clears {
                if let Err(error) = clear.after_shutdown(&profile) {
                    diagnostics::event(&format!("space.clear.failed={error}"));
                } else {
                    diagnostics::event("space.clear.complete");
                }
            }
            if let Some(profile) = ephemeral_profile
                && let Err(error) = fs::remove_dir_all(profile)
            {
                diagnostics::event(&format!("session.ephemeral_profile.cleanup_failed={error}"));
            }
            let _ = cx.update(|cx| cx.quit());
        })
        .detach();
        if !background {
            browser_shell::start_pointer_tracking(cx, browser_window, quitting.clone());
        }
        cx.on_window_closed(move |cx| {
            if cx.windows().is_empty() {
                // Let the CEF shutdown task finish before terminating the GPUI runtime.
                quitting.set(true);
            }
        })
        .detach();
        if !background {
            cx.activate(true);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{SessionStore, Uuid, ephemeral_profile_cache_path, startup_profile};
    use std::{fs, os::unix::fs::PermissionsExt};

    #[test]
    fn invalid_snapshots_use_a_temporary_profile_until_repaired() {
        let root = std::env::temp_dir().join(format!("watra-startup-test-{}", Uuid::new_v4()));
        let open = || SessionStore::open_development(Some(&root));
        let (store, original) = open().unwrap();
        drop(store);
        let first = root.join("session-00000000000000000001.json");
        let second = root.join("session-00000000000000000002.json");
        let valid = fs::read(&first).unwrap();
        fs::write(&first, b"broken").unwrap();
        fs::write(&second, b"{").unwrap();

        let (store, temporary, cache) = startup_profile(open());
        assert!(store.is_none());
        assert_ne!(temporary.profile_id, original.profile_id);
        assert_ne!(temporary.spaces[0].id, original.spaces[0].id);
        assert!(!cache.starts_with(&root));
        assert!(cache.is_dir());
        fs::remove_dir_all(cache).unwrap();
        assert_eq!(fs::read(&first).unwrap(), b"broken");
        assert_eq!(fs::read(&second).unwrap(), b"{");
        assert_eq!(fs::read_dir(&root).unwrap().count(), 3); // Two snapshots and the lock.

        fs::write(first, valid).unwrap();
        let (store, restored, cache) = startup_profile(open());
        assert!(store.is_some());
        assert_eq!(restored, original);
        assert!(cache.starts_with(&root));
        assert_eq!(fs::read(second).unwrap(), b"{");
        drop(store);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn fallback_profiles_are_private_and_unique() {
        let first = ephemeral_profile_cache_path();
        let second = ephemeral_profile_cache_path();
        assert_ne!(first, second);
        assert_eq!(
            fs::metadata(&first).unwrap().permissions().mode() & 0o777,
            0o700
        );
        assert_eq!(
            fs::metadata(&second).unwrap().permissions().mode() & 0o777,
            0o700
        );
        fs::remove_dir_all(first).unwrap();
        fs::remove_dir_all(second).unwrap();
    }
}
