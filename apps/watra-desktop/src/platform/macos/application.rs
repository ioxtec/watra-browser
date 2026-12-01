// CEF shutdown retains and detaches its native AppKit child view.
#![allow(unsafe_code)]

use crate::{
    browser_session::PageEventQueue,
    browser_shell::{self, AddressInteraction, BrowserShell},
    cef_application, cef_pump, diagnostics,
    history::{self, HistoryStore},
    localization::Localization,
    platform::macos::{
        address_editor::AddressLabels,
        renderer_host::{CefRendererDependencies, CefRendererHost},
    },
    session_store::{SavedSession, SessionStore},
    settings,
};
use cef::{ImplBrowser, ImplBrowserHost};
use gpui::{prelude::*, *};
use std::{
    cell::{Cell, RefCell},
    fs,
    os::unix::fs::DirBuilderExt,
    path::PathBuf,
    rc::Rc,
};
use uuid::Uuid;

actions!(
    watra,
    [
        Quit,
        FocusAddress,
        SearchTabs,
        NewTab,
        CloseTab,
        ReopenTab,
        NextTab,
        PreviousTab,
        OpenHistory,
        OpenSettings,
        NewSpace,
        NextSpace,
        PreviousSpace,
        ToggleSidebar
    ]
);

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

pub(crate) fn run() {
    let localization = Localization::from_system();
    diagnostics::event(&format!("localization.selected={}", localization.locale()));
    diagnostics::event("cef.loader.begin");
    let loader = cef::library_loader::LibraryLoader::new(&std::env::current_exe().unwrap(), false);
    assert!(loader.load(), "Failed to load CEF framework");
    diagnostics::event("cef.loader.loaded");
    cef::api_hash(cef::sys::CEF_API_VERSION_LAST, 0);
    cef_application::install();
    Application::new().run(|cx: &mut App| {
        cx.bind_keys([
            KeyBinding::new("cmd-q", Quit, None),
            KeyBinding::new("cmd-,", OpenSettings, None),
            KeyBinding::new("cmd-shift-a", SearchTabs, None),
        ]);
        cx.set_menus(vec![Menu {
            name: "Watra".into(),
            items: vec![
                MenuItem::action(
                    localization.text("settings-shortcut-settings"),
                    OpenSettings,
                ),
                MenuItem::action(localization.text("address-menu-open"), FocusAddress),
                MenuItem::action(localization.text("address-tab-search"), SearchTabs),
                MenuItem::action(localization.text("sidebar-toggle"), ToggleSidebar),
                MenuItem::action(localization.text("history-menu-open"), OpenHistory),
                MenuItem::action(localization.text("menu-reopen-tab"), ReopenTab),
                MenuItem::action(localization.text("menu-quit"), Quit),
            ],
        }]);
        let args = cef::args::Args::new();
        // GPUI owns the event loop; CEF is pumped on the same main thread.
        let arguments: Vec<_> = std::env::args_os().collect();
        let development_profile = arguments.iter().any(|arg| arg == "--watra-dev-profile")
            && arguments.iter().any(|arg| arg == "--use-mock-keychain");
        let stored_session = if development_profile {
            diagnostics::event("session.development_profile");
            SessionStore::open_development()
        } else {
            SessionStore::open()
        };
        let (session_store, saved_session, profile, ephemeral_profile) = match stored_session {
            Ok((store, saved)) => match store.profile_cache_path(&saved.profile_id) {
                Ok(profile) => (Some(Rc::new(RefCell::new(store))), saved, profile, None),
                Err(error) => {
                    diagnostics::event(&format!("session.profile.unavailable={error}"));
                    let profile = ephemeral_profile_cache_path();
                    (None, SavedSession::fresh(), profile.clone(), Some(profile))
                }
            },
            Err(error) => {
                diagnostics::event(&format!("session.restore.failed={error}"));
                let profile = ephemeral_profile_cache_path();
                (None, SavedSession::fresh(), profile.clone(), Some(profile))
            }
        };
        let history_store = Rc::new(RefCell::new(session_store.as_ref().and_then(|store| {
            let directory = match store.borrow().profile_directory(&saved_session.profile_id) {
                Ok(directory) => directory,
                Err(error) => {
                    diagnostics::event(&format!("history.directory.failed={error}"));
                    return None;
                }
            };
            match HistoryStore::open(&directory.join("history.sqlite3")) {
                Ok(history) => Some(history),
                Err(error) => {
                    diagnostics::event(&format!("history.open.failed={error}"));
                    None
                }
            }
        })));
        let settings = cef::Settings {
            external_message_pump: 1,
            root_cache_path: cef::CefString::from(profile.to_str().unwrap()),
            ..Default::default()
        };
        let pump_schedule = cef_pump::PumpSchedule::new();
        let mut cef_app = cef_pump::application(pump_schedule.clone());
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
        let browsers_created = Rc::new(Cell::new(0));
        let browsers_closed = Rc::new(Cell::new(0));
        let navigation_core = Rc::new(RefCell::new(None));
        let shell_core = navigation_core.clone();
        let address_editing = Rc::new(Cell::new(false));
        let pending_address_action = Rc::new(RefCell::new(None));
        let favicons = Rc::new(RefCell::new(std::collections::HashMap::new()));
        let favicon_revision = Rc::new(Cell::new(0));
        let page_events: PageEventQueue = Rc::new(RefCell::new(Vec::new()));
        let address_labels = AddressLabels {
            placeholder: localization.text("address-placeholder"),
            search: localization.text("address-search"),
            open: localization.text("address-open"),
            dismiss: localization.text("address-dismiss"),
            switch_tab: localization.text("address-switch-tab"),
            tab_search: localization.text("address-tab-search"),
            no_tabs: localization.text("address-no-tabs"),
        };
        let renderer = Box::new(CefRendererHost::new(CefRendererDependencies {
            runtime_browsers: runtime_browsers.clone(),
            browsers_created: browsers_created.clone(),
            browsers_closed: browsers_closed.clone(),
            pending_address_action: pending_address_action.clone(),
            address_editing: address_editing.clone(),
            favicons: favicons.clone(),
            favicon_revision: favicon_revision.clone(),
            address_labels,
            page_events: page_events.clone(),
            profile_cache_root: profile.clone(),
        }));
        let history_title = localization.text("history-title");
        let history_empty = localization.text("history-empty");
        let window_localization = localization;
        let startup_session = saved_session.clone();
        let browser_window = cx
            .open_window(
                WindowOptions {
                    // Extend content into the titlebar while keeping native window controls.
                    titlebar: Some(TitlebarOptions {
                        title: Some("Watra".into()),
                        appears_transparent: true,
                        traffic_light_position: None,
                    }),
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    // Keep the address field and browser viewport usable at the smallest size.
                    window_min_size: Some(size(px(760.), px(460.))),
                    ..Default::default()
                },
                |_, cx| {
                    cx.new(|_| {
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
                            startup_session,
                        )
                    })
                },
            )
            .expect("Failed to create Watra window");
        diagnostics::event("window.created");
        history::start_event_tracking(
            cx,
            browser_window,
            page_events,
            history_store.clone(),
            &saved_session,
            quitting.clone(),
        );
        // A new space's first CEF browser waits for its request context to
        // initialize; retry without blocking GPUI's event loop.
        let renderer_retry_requested = quitting.clone();
        cx.spawn(async move |cx| {
            loop {
                gpui::Timer::after(std::time::Duration::from_millis(50)).await;
                if renderer_retry_requested.get()
                    || browser_window
                        .update(cx, |shell, window, cx| {
                            if shell.retry_pending_renderer(window) {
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
            let save_requested = quitting.clone();
            cx.spawn(async move |cx| {
                let mut last_saved = None;
                while !save_requested.get() {
                    gpui::Timer::after(std::time::Duration::from_millis(500)).await;
                    let Ok(session) =
                        browser_window.update(cx, |shell, _, _| shell.saved_session())
                    else {
                        break;
                    };
                    if last_saved.as_ref() != Some(&session) {
                        match store.borrow_mut().save(&session) {
                            Ok(()) => last_saved = Some(session),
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
            KeyBinding::new("cmd-l", FocusAddress, None),
            KeyBinding::new("cmd-s", ToggleSidebar, None),
            KeyBinding::new("cmd-t", NewTab, None),
            KeyBinding::new("cmd-w", CloseTab, None),
            KeyBinding::new("cmd-shift-t", ReopenTab, None),
            KeyBinding::new("ctrl-tab", NextTab, None),
            KeyBinding::new("ctrl-shift-tab", PreviousTab, None),
            KeyBinding::new("cmd-y", OpenHistory, None),
            KeyBinding::new("cmd-alt-n", NewSpace, None),
            KeyBinding::new("cmd-alt-Right", NextSpace, None),
            KeyBinding::new("cmd-alt-Left", PreviousSpace, None),
        ]);
        cx.on_action(move |_: &OpenSettings, cx| {
            cx.defer(move |cx| settings::open(browser_window, cx));
        });
        let history_for_action = history_store.clone();
        let profile_for_history = saved_session.profile_id.clone();
        cx.on_action(move |_: &OpenHistory, cx| {
            let history_for_action = history_for_action.clone();
            let profile_for_history = profile_for_history.clone();
            let title = history_title.clone();
            let empty_message = history_empty.clone();
            cx.defer(move |cx| {
                let space = browser_window
                    .update(cx, |shell, _, _| {
                        (
                            shell.active_space_id().to_owned(),
                            shell.active_space_name().to_owned(),
                        )
                    })
                    .ok();
                let space_id = space.as_ref().map(|(id, _)| id.clone());
                let title = space.map_or(title.clone(), |(_, name)| format!("{title} — {name}"));
                let visits = history_for_action
                    .borrow()
                    .as_ref()
                    .zip(space_id.as_deref())
                    .and_then(|(store, space_id)| {
                        match store.recent(&profile_for_history, space_id, 100) {
                            Ok(visits) => Some(visits),
                            Err(error) => {
                                diagnostics::event(&format!("history.read.failed={error}"));
                                None
                            }
                        }
                    })
                    .unwrap_or_default();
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
                    move |_, cx| {
                        cx.new(|_| history::HistoryView {
                            visits,
                            space_id: space_id.unwrap_or_default(),
                            browser_window,
                            title,
                            empty_message,
                        })
                    },
                );
            });
        });
        cx.on_action(move |_: &FocusAddress, cx| {
            // Menu dispatch temporarily owns the current window; focus after it returns.
            cx.defer(move |cx| {
                let _ = browser_window.update(cx, |shell, _, cx| {
                    shell.focus_address();
                    cx.notify();
                });
            });
        });
        cx.on_action(move |_: &SearchTabs, cx| {
            cx.defer(move |cx| {
                let _ = browser_window.update(cx, |shell, _, cx| {
                    shell.focus_tab_search();
                    cx.notify();
                });
            });
        });
        cx.on_action(move |_: &ToggleSidebar, cx| {
            cx.defer(move |cx| {
                let _ = browser_window.update(cx, |shell, _, cx| {
                    shell.set_sidebar_open(!shell.sidebar_open());
                    cx.notify();
                });
            });
        });
        cx.on_action(move |_: &NewTab, cx| {
            cx.defer(move |cx| {
                let _ = browser_window.update(cx, |shell, window, cx| {
                    shell.create_tab(window);
                    cx.notify();
                });
            });
        });
        cx.on_action(move |_: &NewSpace, cx| {
            cx.defer(move |cx| {
                let _ = browser_window.update(cx, |shell, window, cx| {
                    shell.create_space(window);
                    cx.notify();
                });
            });
        });
        cx.on_action(move |_: &NextSpace, cx| {
            cx.defer(move |cx| {
                let _ = browser_window.update(cx, |shell, window, cx| {
                    shell.switch_space_relative(1, window);
                    cx.notify();
                });
            });
        });
        cx.on_action(move |_: &PreviousSpace, cx| {
            cx.defer(move |cx| {
                let _ = browser_window.update(cx, |shell, window, cx| {
                    shell.switch_space_relative(-1, window);
                    cx.notify();
                });
            });
        });
        cx.on_action(move |_: &CloseTab, cx| {
            cx.defer(move |cx| {
                let _ = browser_window.update(cx, |shell, window, cx| {
                    let active_tab = shell.active_tab;
                    shell.close_tab(active_tab, window);
                    cx.notify();
                });
            });
        });
        cx.on_action(move |_: &ReopenTab, cx| {
            cx.defer(move |cx| {
                let _ = browser_window.update(cx, |shell, window, cx| {
                    shell.reopen_last_closed_tab(window);
                    cx.notify();
                });
            });
        });
        cx.on_action(move |_: &NextTab, cx| {
            cx.defer(move |cx| {
                let _ = browser_window.update(cx, |shell, window, cx| {
                    shell.switch_tab_relative(1, window);
                    cx.notify();
                });
            });
        });
        cx.on_action(move |_: &PreviousTab, cx| {
            cx.defer(move |cx| {
                let _ = browser_window.update(cx, |shell, window, cx| {
                    shell.switch_tab_relative(-1, window);
                    cx.notify();
                });
            });
        });
        let quit_requested = quitting.clone();
        cx.on_action(move |_: &Quit, _| quit_requested.set(true));
        let close_requested = quitting.clone();
        let _ = browser_window.update(cx, |_, window, cx| {
            window.on_window_should_close(cx, move |_, _| {
                // A native close may arrive while GPUI owns this window; only signal here.
                // CEF requests a second native close while destroying its child browser.
                close_requested.replace(true)
            });
        });
        let shutdown_requested = quitting.clone();
        let shutdown_store = session_store;
        cx.spawn(async move |cx| {
            while !shutdown_requested.get() {
                gpui::Timer::after(std::time::Duration::from_millis(10)).await;
            }
            diagnostics::event("shutdown.begin");
            let _ = browser_window.update(cx, |shell, _, _| {
                if let Some(store) = &shutdown_store
                    && let Err(error) = store.borrow_mut().save(&shell.saved_session())
                {
                    diagnostics::event(&format!("session.shutdown_save.failed={error}"));
                }
                shell.detach_sessions_for_shutdown();
            });
            diagnostics::event("shutdown.sessions.detached");
            let browsers = runtime_browsers.borrow_mut().drain(..).collect::<Vec<_>>();
            diagnostics::event(&format!("shutdown.browsers.closing={}", browsers.len()));
            for browser in browsers {
                if let Some(host) = browser.host() {
                    // The embedded NSView must leave the hierarchy before CEF can finish closing.
                    let native_view = unsafe {
                        objc2::rc::Retained::<objc2_app_kit::NSView>::retain(
                            host.window_handle().cast(),
                        )
                    };
                    host.close_browser(1);
                    if let Some(view) = native_view {
                        view.removeFromSuperview();
                    }
                }
                drop(browser);
            }
            // Keep pumping until every tab has reported its native close callback.
            let mut wait_ticks = 0usize;
            while browsers_closed.get() < browsers_created.get() {
                gpui::Timer::after(std::time::Duration::from_millis(10)).await;
                wait_ticks += 1;
                if wait_ticks.is_multiple_of(500) {
                    diagnostics::event(&format!(
                        "shutdown.browsers.waiting closed={} created={}",
                        browsers_closed.get(),
                        browsers_created.get()
                    ));
                }
            }
            diagnostics::event("shutdown.browsers.closed");
            runtime_stopped.set(true);
            cef_pump.stop();
            cef::shutdown();
            diagnostics::event("shutdown.cef.stopped");
            if let Some(profile) = ephemeral_profile
                && let Err(error) = fs::remove_dir_all(profile)
            {
                diagnostics::event(&format!("session.ephemeral_profile.cleanup_failed={error}"));
            }
            let _ = cx.update(|cx| cx.quit());
        })
        .detach();
        browser_shell::start_pointer_tracking(cx, browser_window, quitting.clone());
        cx.on_window_closed(move |cx| {
            if cx.windows().is_empty() {
                // Let the CEF shutdown task finish before terminating the GPUI runtime.
                quitting.set(true);
            }
        })
        .detach();
        cx.activate(true);
    });
}

#[cfg(test)]
mod tests {
    use super::ephemeral_profile_cache_path;
    use std::{fs, os::unix::fs::PermissionsExt};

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
