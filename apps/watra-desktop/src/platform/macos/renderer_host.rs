// CEF child views are hosted and resized through the AppKit FFI.
#![allow(unsafe_code)]

use super::content_blocking::{SharedFilter, blocked_resource};
use super::downloads::Downloads;
use super::media_playback::MediaMonitor;
use super::native_find::{FindLabels, FindSession, NativeFind};
use super::page_darkening::PageDarkeningOverride;
use super::page_scroll::PageScroll;
use super::pdf_reading::PdfReading;
use super::picture_in_picture::{self, Activity, Mode};
use super::tab_activity::{ActivityCheck, ActivityResult};
use super::terminal_view::TerminalView;
use crate::page_darkening::PageDarkening;
use crate::{
    address_layout::{PAGE_FRAME, PAGE_INSET, PAGE_RADIUS, page_bounds},
    address_suggestions::{AddressAction, AddressCandidate},
    browser_session::{TabEvent, TabEventQueue},
    browser_shell::{FaviconStore, new_tab},
    content_blocking::SiteExceptions,
    diagnostics,
    downloads::{DownloadId, DownloadRow},
    media_playback::{MediaAction, MediaCard},
    platform::macos::address_editor::{AddressEditor, AddressLabels},
    renderer_host::{
        InitialPage, PdfCard, PdfStep, PeekEvent, RendererHost, RendererLayout, TabSuspension,
        TerminalPresentation,
    },
    session_store::{ScrollPosition, SessionStore},
};
use ::cef::{
    Browser, CefString, ImplBrowser, ImplBrowserHost, ImplCookieManager, ImplFrame,
    ImplRequestContext, ImplRequestContextHandler, RequestContextHandler,
    WrapRequestContextHandler,
};
use cef::rc::Rc as _;
use cocoa::{
    appkit::{NSView, NSViewHeightSizable, NSViewWidthSizable},
    base::id,
};
use gpui::{App, Window};
use objc2::rc::Retained;
use objc2_foundation::{NSPoint, NSSize};
use raw_window_handle::{AppKitWindowHandle, RawWindowHandle};
use std::{
    cell::{Cell, OnceCell, RefCell},
    collections::HashMap,
    io,
    num::NonZeroU32,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use watra_engine_api::{BrowserEngine, PageEvent};
use watra_engine_cef::{
    BrowserTracker, CefEngine, ClientInteractions, LinkMenuLabels, LiveCefBrowser,
    NavigationCallbacks, TabLifetime, create_client, install_peek_gesture,
};

const SPACE_CONTEXT_RETRY_INTERVAL: Duration = Duration::from_secs(2);

struct BrowserTab {
    id: u64,
    space_id: String,
    browser: Browser,
    frame: Option<objc2_foundation::NSRect>,
    lifetime: Rc<TabLifetime>,
    _peek_gesture: Option<cef::Registration>,
    scroll: Option<Rc<PageScroll>>,
    scroll_observer: OnceCell<cef::Registration>,
    document_generation: Rc<Cell<u64>>,
    capturing_media: Rc<Cell<bool>>,
    picture_in_picture: Option<cef::Registration>,
    terminal: Rc<TerminalView>,
    darkening: Rc<PageDarkeningOverride>,
    media_monitor: Option<MediaMonitor>,
    pdf_reading: Option<Rc<PdfReading>>,
}

impl BrowserTab {
    fn view(&self) -> Option<Retained<objc2_app_kit::NSView>> {
        let host = self.browser.host()?;
        unsafe { Retained::retain(host.window_handle().cast()) }
    }

    fn leave_fullscreen(&self) {
        if let Some(host) = self.browser.host().filter(|host| host.is_fullscreen() != 0) {
            host.exit_fullscreen(0);
        }
        if let Some(view) = self.view().filter(|view| view.isInFullScreenMode()) {
            unsafe { view.exitFullScreenModeWithOptions(None) };
        }
    }

    fn sample_scroll(&self) {
        if let Some(scroll) = &self.scroll {
            scroll.sample(&self.browser, &self.scroll_observer);
        }
    }

    fn has_page_focus(&self) -> bool {
        let Some(view) = self.view() else {
            return false;
        };
        view.window()
            .and_then(|window| window.firstResponder())
            .and_then(|responder| responder.downcast::<objc2_app_kit::NSView>().ok())
            .is_some_and(|responder| responder.isDescendantOf(&view))
    }
}

pub(super) fn close_embedded_browser(browser: &Browser) {
    let Some(host) = browser.host() else {
        return;
    };
    // Keep the child view alive across CEF's close callback, then detach it from AppKit.
    let view = unsafe { Retained::<objc2_app_kit::NSView>::retain(host.window_handle().cast()) };
    host.close_browser(1);
    if let Some(view) = view {
        view.removeFromSuperview();
    }
}

struct SpaceRequestContext {
    context: cef::RequestContext,
    ready: Arc<AtomicBool>,
    expected_cache_path: Option<PathBuf>,
    verified: Cell<Option<bool>>,
    cookie_checkpoint: CookieCheckpoint,
}

struct CookieCheckpoint {
    navigation_finished: Rc<Cell<bool>>,
    next_navigation: Cell<Instant>,
    next_periodic: Cell<Instant>,
}

impl CookieCheckpoint {
    fn new(now: Instant) -> Self {
        Self {
            navigation_finished: Rc::new(Cell::new(false)),
            next_navigation: Cell::new(now),
            next_periodic: Cell::new(now + Duration::from_secs(5)),
        }
    }

    fn take_due(&self, now: Instant) -> bool {
        // Checkpoint sooner after an HTTP navigation and still cover changes made by scripts.
        let periodic_due = now >= self.next_periodic.get();
        let navigation_due = self.navigation_finished.get() && now >= self.next_navigation.get();
        if !periodic_due && !navigation_due {
            return false;
        }
        self.navigation_finished.set(false);
        self.next_navigation.set(now + Duration::from_secs(1));
        self.next_periodic.set(now + Duration::from_secs(5));
        true
    }
}

impl SpaceRequestContext {
    fn start(cache_path: Option<PathBuf>, filter: SharedFilter) -> io::Result<Self> {
        let settings = cef::RequestContextSettings {
            cache_path: cache_path
                .as_deref()
                .map(|path| cef::CefString::from(path.to_string_lossy().as_ref()))
                .unwrap_or_default(),
            persist_session_cookies: i32::from(cache_path.is_some()),
            ..Default::default()
        };
        let ready = Arc::new(AtomicBool::new(false));
        let mut handler = SpaceContextHandler::new(ready.clone(), filter);
        let context = cef::request_context_create_context(Some(&settings), Some(&mut handler))
            .ok_or_else(|| io::Error::other("CEF rejected the Space request context"))?;
        Ok(Self {
            context,
            ready,
            expected_cache_path: cache_path,
            verified: Cell::new(None),
            cookie_checkpoint: CookieCheckpoint::new(Instant::now()),
        })
    }

    fn usable<'a>(
        &self,
        space_id: &str,
        peers: impl Iterator<Item = &'a SpaceRequestContext>,
    ) -> Option<cef::RequestContext> {
        if !self.ready.load(Ordering::Acquire) {
            return None;
        }
        let valid = self.verified.get().unwrap_or_else(|| {
            let actual = CefString::from(&self.context.cache_path()).to_string();
            let valid = self.context.is_global() == 0
                && matches_cache_path(self.expected_cache_path.as_deref(), &actual)
                && peers
                    .filter(|peer| peer.verified.get() == Some(true))
                    .all(|peer| {
                        self.context
                            .is_sharing_with(Some(&mut peer.context.clone()))
                            == 0
                    });
            if crate::session_store::is_private_space(space_id) {
                return valid;
            }
            if !valid {
                diagnostics::event(&format!("space.context.storage_mismatch id={space_id}"));
            } else {
                let storage = if self.expected_cache_path.is_some() {
                    "disk"
                } else {
                    "memory"
                };
                diagnostics::event(&format!(
                    "space.context.isolated storage={storage} id={space_id}"
                ));
            }
            self.verified.set(Some(valid));
            valid
        });
        valid.then(|| self.context.clone())
    }
}

fn matches_cache_path(expected: Option<&Path>, actual: &str) -> bool {
    let Some(expected) = expected else {
        return actual.is_empty();
    };
    !actual.is_empty()
        && std::fs::symlink_metadata(expected).is_ok_and(|metadata| metadata.is_dir())
        && expected.canonicalize().is_ok_and(|expected| {
            Path::new(actual)
                .canonicalize()
                .is_ok_and(|actual| actual == expected)
        })
}

cef::wrap_request_context_handler! {
    struct SpaceContextHandler {
        ready: Arc<AtomicBool>,
        filter: SharedFilter,
    }

    impl RequestContextHandler {
        fn on_request_context_initialized(&self, _context: Option<&mut cef::RequestContext>) {
            self.ready.store(true, Ordering::Release);
        }

        fn resource_request_handler(
            &self,
            browser: Option<&mut Browser>,
            frame: Option<&mut cef::Frame>,
            request: Option<&mut cef::Request>,
            is_navigation: i32,
            is_download: i32,
            request_initiator: Option<&CefString>,
            _disable_default_handling: Option<&mut i32>,
        ) -> Option<cef::ResourceRequestHandler> {
            blocked_resource(&self.filter, browser?, frame.as_deref(), request_initiator, request?, is_navigation != 0, is_download != 0)
        }
    }
}

pub(crate) struct CefRendererHost {
    detached: Option<super::tab_window::TabWindow>,
    tabs: Vec<BrowserTab>,
    permissions: Rc<super::permissions::Requests>,
    peek: Option<BrowserTab>,
    peek_events: Rc<RefCell<Vec<PeekEvent>>>,
    active_tab: Option<u64>,
    second_pane: Option<u64>,
    picture_in_picture_activity: Rc<Activity>,
    focus_after_close: Option<u64>,
    address_editor: Option<AddressEditor>,
    native_find: Option<NativeFind>,
    find_session: Rc<FindSession>,
    find_labels: FindLabels,
    runtime_browsers: Rc<RefCell<Vec<Browser>>>,
    browser_tracker: Rc<BrowserTracker>,
    favicons: FaviconStore,
    favicon_revision: Rc<Cell<usize>>,
    pending_address_action: Rc<RefCell<Option<AddressAction>>>,
    address_editing: Rc<Cell<bool>>,
    address_labels: AddressLabels,
    link_menu_labels: LinkMenuLabels,
    terminal_view_label: String,
    page_darkening: Rc<RefCell<PageDarkening>>,
    tab_events: TabEventQueue,
    profile_cache_root: Option<PathBuf>,
    space_contexts: HashMap<String, SpaceRequestContext>,
    ad_filters: HashMap<String, SharedFilter>,
    context_retry_after: HashMap<String, Instant>,
    activity_check: Option<ActivityCheck>,
    downloads: Rc<Downloads>,
    download_revision: usize,
    media_changes: HashMap<String, Rc<Cell<bool>>>,
    download_browsers: Vec<BrowserTab>,
}

/// Dependencies shared with the application lifecycle and native address editor.
pub(crate) struct CefRendererDependencies {
    pub(crate) runtime_browsers: Rc<RefCell<Vec<Browser>>>,
    pub(crate) browser_tracker: Rc<BrowserTracker>,
    pub(crate) pending_address_action: Rc<RefCell<Option<AddressAction>>>,
    pub(crate) address_editing: Rc<Cell<bool>>,
    pub(crate) favicons: FaviconStore,
    pub(crate) favicon_revision: Rc<Cell<usize>>,
    pub(crate) address_labels: AddressLabels,
    pub(crate) find_labels: FindLabels,
    pub(crate) link_menu_labels: LinkMenuLabels,
    pub(crate) terminal_view_label: String,
    pub(crate) tab_events: TabEventQueue,
    pub(crate) profile_cache_root: Option<PathBuf>,
}

impl CefRendererHost {
    pub(crate) fn new(dependencies: CefRendererDependencies) -> Self {
        Self {
            detached: None,
            tabs: Vec::new(),
            permissions: Rc::default(),
            peek: None,
            peek_events: Rc::default(),
            active_tab: None,
            second_pane: None,
            picture_in_picture_activity: Rc::default(),
            focus_after_close: None,
            address_editor: None,
            native_find: None,
            find_session: Rc::default(),
            find_labels: dependencies.find_labels,
            runtime_browsers: dependencies.runtime_browsers,
            browser_tracker: dependencies.browser_tracker,
            favicons: dependencies.favicons,
            favicon_revision: dependencies.favicon_revision,
            pending_address_action: dependencies.pending_address_action,
            address_editing: dependencies.address_editing,
            address_labels: dependencies.address_labels,
            link_menu_labels: dependencies.link_menu_labels,
            terminal_view_label: dependencies.terminal_view_label,
            page_darkening: Default::default(),
            tab_events: dependencies.tab_events,
            profile_cache_root: dependencies.profile_cache_root,
            space_contexts: HashMap::new(),
            ad_filters: HashMap::new(),
            context_retry_after: HashMap::new(),
            activity_check: None,
            downloads: Rc::default(),
            download_revision: 0,
            media_changes: HashMap::new(),
            download_browsers: Vec::new(),
        }
    }

    fn context_for_space(
        &mut self,
        space_id: &str,
    ) -> Option<(cef::RequestContext, Rc<Cell<bool>>)> {
        // CEF initializes a new context asynchronously. The shell
        // retries browser creation after this handler reports readiness.
        if let Some(context) = self.space_contexts.get(space_id) {
            let peers = self
                .space_contexts
                .iter()
                .filter_map(|(id, peer)| (id != space_id).then_some(peer));
            let usable = context.usable(space_id, peers).map(|request| {
                (
                    request,
                    context.cookie_checkpoint.navigation_finished.clone(),
                )
            });
            if context.verified.get() == Some(false) {
                // Discard the failed context before retrying. It never hosted a tab.
                self.space_contexts.remove(space_id);
                self.defer_context_retry(space_id);
            } else if usable.is_some() {
                self.context_retry_after.remove(space_id);
            }
            return usable;
        }
        if self
            .context_retry_after
            .get(space_id)
            .is_some_and(|retry_after| Instant::now() < *retry_after)
        {
            return None;
        }
        let context = match self
            .profile_cache_root
            .as_deref()
            .filter(|_| !crate::session_store::is_private_space(space_id))
            .map(|root| SessionStore::space_cache_path(root, space_id))
            .transpose()
            .and_then(|path| {
                let filter = self.ad_filters.entry(space_id.to_owned()).or_default();
                SpaceRequestContext::start(path, filter.clone())
            }) {
            Ok(context) => context,
            Err(error) => {
                // The shell polls for readiness frequently, even while the cache is unavailable.
                self.defer_context_retry(space_id);
                diagnostics::event(&format!("space.cache.failed id={space_id} error={error}"));
                return None;
            }
        };
        if !crate::session_store::is_private_space(space_id) {
            diagnostics::event(&format!("space.context.created id={space_id}"));
        }
        self.space_contexts.insert(space_id.to_owned(), context);
        // Reuse the same readiness and isolation checks even if CEF initializes inline.
        self.context_for_space(space_id)
    }

    fn defer_context_retry(&mut self, space_id: &str) {
        self.context_retry_after.insert(
            space_id.to_owned(),
            Instant::now() + SPACE_CONTEXT_RETRY_INTERVAL,
        );
    }

    fn create_browser(
        &mut self,
        parent: &AppKitWindowHandle,
        layout: RendererLayout,
        space_id: &str,
        tab_id: Option<u64>,
        initial_page: InitialPage<'_>,
        activate: bool,
    ) -> Option<Box<dyn BrowserEngine>> {
        let (mut request_context, navigation_finished) = self.context_for_space(space_id)?;
        let (page, top, bottom) = Self::surface_bounds(layout.viewport_width, layout, tab_id);
        let info = cef::WindowInfo {
            runtime_style: cef::RuntimeStyle::ALLOY,
            ..Default::default()
        }
        .set_as_child(
            parent.ns_view.as_ptr().cast(),
            &cef::Rect {
                x: page.left as i32,
                y: bottom as i32,
                width: page.width as i32,
                height: (layout.viewport_height - top - bottom).max(1.) as i32,
            },
        );
        let lifetime = Rc::new(TabLifetime::new(self.browser_tracker.clone()));
        let favicon_store = self.favicons.clone();
        let favicon_revision = self.favicon_revision.clone();
        let favicon_lifetime = lifetime.clone();
        let favicon_clear_store = self.favicons.clone();
        let favicon_clear_revision = self.favicon_revision.clone();
        let favicon_clear_lifetime = lifetime.clone();
        let tab_events = self.tab_events.clone();
        let events_lifetime = lifetime.clone();
        let peek_events = self.peek_events.clone();
        let find_session = Rc::downgrade(&self.find_session);
        let pdf_reading = tab_id.map(|_| Rc::new(PdfReading::new(&initial_page)));
        let pdf_events = pdf_reading.clone();
        let scroll = tab_id.map(|_| Rc::new(PageScroll::new(&initial_page)));
        let scroll_events = scroll.clone();
        let scroll_load = scroll.clone();
        let document_generation = Rc::new(Cell::new(0u64));
        let generation_for_events = document_generation.clone();
        let capturing_media = Rc::new(Cell::new(false));
        let capture_for_events = capturing_media.clone();
        let page_event = Rc::new(move |event| {
            if matches!(
                event,
                PageEvent::DocumentStarted
                    | PageEvent::RendererAvailabilityChanged { available: false }
            ) {
                generation_for_events.set(generation_for_events.get().wrapping_add(1));
            }
            if !events_lifetime.is_open() {
                return;
            }
            if let Some((tab_id, scroll)) = tab_id.zip(scroll_events.as_ref()) {
                match &event {
                    PageEvent::DocumentStarted => {
                        scroll.document_started();
                        if let Some(reading) = &pdf_events {
                            reading.document_started();
                        }
                    }
                    PageEvent::AddressChanged { url } => {
                        if let Some(reading) = &pdf_events {
                            reading.address_changed(url);
                        }
                    }
                    PageEvent::RendererAvailabilityChanged { available: false } => {
                        scroll.renderer_stopped();
                        if let Some(reading) = &pdf_events {
                            reading.renderer_stopped();
                        }
                    }
                    _ => {}
                }
                tab_events
                    .borrow_mut()
                    .push((tab_id, TabEvent::Page(event)));
            } else {
                let event = match event {
                    PageEvent::CancelPressed => PeekEvent::Cancel,
                    PageEvent::AddressChanged { .. } => PeekEvent::AddressChanged,
                    PageEvent::RendererAvailabilityChanged { available } => {
                        PeekEvent::RendererAvailability(available)
                    }
                    _ => return,
                };
                peek_events.borrow_mut().push(event);
            }
        });
        let terminal = Rc::new(TerminalView::default());
        let terminal_for_load = terminal.clone();
        let terminal_for_start = terminal.clone();
        let darkening = Rc::new(PageDarkeningOverride::default());
        let darkening_for_start = darkening.clone();
        let darkening_settings = self.page_darkening.clone();
        let darkening_lifetime = lifetime.clone();
        let terminal_label = self.terminal_view_label.clone();
        let terminal_lifetime = lifetime.clone();
        let mut client = create_client(
            lifetime.clone(),
            Rc::new(move |bytes| {
                let Some(tab_id) = tab_id else {
                    return;
                };
                if !favicon_lifetime.is_open() || bytes.is_empty() {
                    return;
                }
                diagnostics::event(&format!("favicon.stored tab={tab_id} size={}", bytes.len()));
                favicon_store.borrow_mut().insert(
                    tab_id,
                    std::sync::Arc::new(gpui::Image::from_bytes(gpui::ImageFormat::Png, bytes)),
                );
                favicon_revision.set(favicon_revision.get().wrapping_add(1));
            }),
            Rc::new(move || {
                let Some(tab_id) = tab_id else {
                    return;
                };
                if favicon_clear_lifetime.is_open()
                    && favicon_clear_store.borrow_mut().remove(&tab_id).is_some()
                {
                    favicon_clear_revision.set(favicon_clear_revision.get().wrapping_add(1));
                }
            }),
            Rc::new(|message| diagnostics::event(&message)),
            page_event.clone(),
            NavigationCallbacks {
                media_access_changed: Rc::new(move |active| capture_for_events.set(active)),
                main_document_started: Rc::new(move |browser, url| {
                    if darkening_lifetime.is_open() {
                        darkening_for_start.apply(
                            browser,
                            url,
                            &darkening_settings.borrow(),
                            terminal_for_start.presentation(),
                            true,
                        );
                    }
                }),
                main_document_loaded: Rc::new(move |browser| {
                    if terminal_lifetime.is_open() {
                        terminal_for_load.document_loaded(browser, &terminal_label);
                    }
                }),
                finished: Rc::new(move || navigation_finished.set(true)),
                find_event: Rc::new(move |event| {
                    if let Some(session) = find_session.upgrade() {
                        session.handle_event(event);
                    }
                }),
                main_frame_loaded: Rc::new(move |frame, url, status| {
                    if let Some(scroll) = &scroll_load {
                        scroll.load_finished(frame, url, status);
                    }
                }),
            },
            ClientInteractions {
                permissions: tab_id.map(|_| self.permissions.handler(document_generation.clone())),
                link_menu_labels: tab_id.map(|_| self.link_menu_labels.clone()),
                downloads: tab_id.map(|id| self.downloads.handler(id, space_id)),
            },
        );
        let previous_focus = if activate {
            None
        } else {
            let parent_view = unsafe { &*parent.ns_view.as_ptr().cast::<objc2_app_kit::NSView>() };
            parent_view
                .window()
                .and_then(|window| window.firstResponder().map(|responder| (window, responder)))
        };
        let browser = cef::browser_host_create_browser_sync(
            Some(&info),
            Some(&mut client),
            Some(&cef::CefString::from(initial_page.url)),
            Some(&cef::BrowserSettings::default()),
            None,
            Some(&mut request_context),
        );
        let Some(browser) = browser else {
            diagnostics::event("cef.browser.create_failed");
            return None;
        };

        self.runtime_browsers.borrow_mut().push(browser.clone());
        let tab = BrowserTab {
            id: tab_id.unwrap_or_default(),
            space_id: space_id.to_owned(),
            browser: browser.clone(),
            frame: None,
            lifetime,
            _peek_gesture: tab_id.and_then(|_| install_peek_gesture(&browser, page_event)),
            scroll,
            scroll_observer: OnceCell::new(),
            document_generation,
            capturing_media,
            picture_in_picture: None,
            terminal,
            darkening,
            media_monitor: pdf_reading.as_ref().and_then(|reading| {
                let dirty = self.media_changes.entry(space_id.to_owned()).or_default();
                MediaMonitor::start(&browser, dirty.clone(), reading.clone())
            }),
            pdf_reading,
        };
        if !activate {
            Self::set_tab_visible(&tab, false);
        }
        // CEF can claim keyboard focus during creation, even for a background tab.
        if let Some((window, responder)) = previous_focus
            && window
                .firstResponder()
                .is_none_or(|current| !std::ptr::eq(&*current, &*responder))
        {
            window.makeFirstResponder(Some(&responder));
        }
        if let Some(tab_id) = tab_id {
            self.tabs.push(tab);
            if activate {
                self.activate_tab(tab_id, true, None);
            } else if let Some(search) = &self.native_find {
                search.raise_if_visible();
            }
            eprintln!("CEF browser created for tab {tab_id}");
            diagnostics::event("cef.browser.created");
        } else {
            self.peek = Some(tab);
        }
        Some(Box::new(CefEngine::new(LiveCefBrowser::new(browser))))
    }

    fn surface_bounds(
        width: f32,
        layout: RendererLayout,
        tab_id: Option<u64>,
    ) -> (crate::address_layout::HorizontalBounds, f32, f32) {
        let page = page_bounds(width, layout.sidebar_width);
        if let Some(tab_id) = tab_id {
            let pane = layout
                .split_view
                .map_or(page, |split| split.pane(page, tab_id));
            (
                pane.inset(PAGE_FRAME),
                layout.page_top + PAGE_FRAME,
                PAGE_INSET + PAGE_FRAME,
            )
        } else {
            crate::browser_shell::peek::surface_bounds(page, layout.page_top)
        }
    }

    fn resize_browser(
        tab: &mut BrowserTab,
        layout: RendererLayout,
        peek: bool,
        restore_page_focus: bool,
    ) {
        let Some(host) = tab.browser.host() else {
            return;
        };
        let view = host.window_handle() as id;
        if view.is_null() {
            return;
        }
        let native_view = unsafe { &*view.cast::<objc2_app_kit::NSView>() };
        // AppKit owns the frame until it restores the view to the original pane.
        if native_view.isInFullScreenMode() {
            return;
        }
        if restore_page_focus && !native_view.isHidden() {
            host.set_focus(1);
        }
        let Some(parent) = (unsafe { native_view.superview() }) else {
            return;
        };
        let bounds = parent.bounds();
        let (page, top, bottom) =
            Self::surface_bounds(bounds.size.width as f32, layout, (!peek).then_some(tab.id));
        let y = if parent.isFlipped() { top } else { bottom };
        let frame = objc2_foundation::NSRect::new(
            NSPoint::new(
                bounds.origin.x + f64::from(page.left),
                bounds.origin.y + f64::from(y),
            ),
            NSSize::new(
                f64::from(page.width),
                (bounds.size.height - f64::from(top + bottom)).max(1.),
            ),
        );
        if tab.frame == Some(frame) {
            return;
        }
        if tab.frame.is_none() {
            unsafe { view.setAutoresizingMask_(NSViewWidthSizable | NSViewHeightSizable) };
            native_view.setWantsLayer(true);
            if let Some(layer) = native_view.layer() {
                unsafe {
                    let radius = PAGE_RADIUS - if peek { 0. } else { PAGE_FRAME };
                    let _: () = objc2::msg_send![&*layer, setCornerRadius: f64::from(radius)];
                }
                layer.setMasksToBounds(true);
            }
        }
        native_view.setFrame(frame);
        tab.frame = Some(frame);
    }

    fn remove_browser(&mut self, tab_id: u64, focus_replacement: Option<u64>) {
        if self.detached.as_ref().is_some_and(|w| w.id == tab_id) {
            self.dock_tab();
        }
        if self
            .activity_check
            .as_ref()
            .is_some_and(|check| check.tab_id == tab_id)
        {
            self.activity_check.take();
        }
        let Some(index) = self.tabs.iter().position(|tab| tab.id == tab_id) else {
            return;
        };
        if self.active_tab == Some(tab_id) {
            self.close_find();
        }
        let tab = self.tabs.remove(index);
        tab.leave_fullscreen();
        if self.active_tab == Some(tab_id) {
            self.focus_after_close = focus_replacement.filter(|_| tab.has_page_focus());
            self.active_tab = None;
            self.downloads.set_active(None);
        }
        self.downloads.abandon_choice(tab_id);
        tab.lifetime.close();
        if self.downloads.holds_tab(tab_id) {
            Self::set_tab_visible(&tab, false);
            if let Some(host) = tab.browser.host() {
                host.set_audio_muted(1);
            }
            self.download_browsers.push(tab);
        } else {
            self.dispose_browser(&tab.browser);
        }
    }

    fn dispose_browser(&self, browser: &Browser) {
        close_embedded_browser(browser);
        self.runtime_browsers
            .borrow_mut()
            .retain(|other| other.identifier() != browser.identifier());
    }

    fn retire_download_browsers(&mut self) {
        let mut index = 0;
        while index < self.download_browsers.len() {
            if self.downloads.holds_tab(self.download_browsers[index].id) {
                index += 1;
            } else {
                let tab = self.download_browsers.swap_remove(index);
                self.dispose_browser(&tab.browser);
            }
        }
    }

    fn pane_tabs(&self) -> impl Iterator<Item = &BrowserTab> {
        self.tabs.iter().filter(|tab| {
            Some(tab.id) == self.active_tab
                || Some(tab.id) == self.second_pane
                || self.detached.as_ref().is_some_and(|w| w.id == tab.id)
        })
    }

    fn set_tab_visible(tab: &BrowserTab, visible: bool) {
        if let Some(view) = tab.view() {
            if !visible && !view.isHidden() {
                tab.leave_fullscreen();
                tab.sample_scroll();
            }
            view.setHidden(!visible);
        }
    }
    fn run_picture_in_picture(&mut self, tab_id: u64, mode: Mode) {
        if let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == tab_id)
            && let Some(registration) = picture_in_picture::run(
                &tab.browser,
                tab_id,
                self.picture_in_picture_activity.clone(),
                mode,
            )
        {
            tab.picture_in_picture = Some(registration);
        }
    }
}

impl RendererHost for CefRendererHost {
    fn site_task(
        &self,
        space: &str,
        request: crate::site_data::Request,
    ) -> Option<crate::site_data::Task> {
        let context = self.space_contexts.get(space)?;
        if context.verified.get() != Some(true) {
            return None;
        }
        let tab = self
            .tabs
            .iter()
            .find(|tab| Some(tab.id) == self.active_tab && tab.space_id == space)?;
        super::site_data::start(&context.context, &tab.browser, request)
    }

    fn prepare_space_clear(&self, space: &str) -> Option<crate::site_data::ScheduledClear> {
        let context = self.space_contexts.get(space)?;
        let root = self.profile_cache_root.as_deref()?;
        if context.verified.get() != Some(true)
            || context.expected_cache_path.as_ref()? != &root.join(space)
        {
            return None;
        }
        crate::site_data::ScheduledClear::new(root, space).ok()
    }

    fn initialize(
        &mut self,
        parent: RawWindowHandle,
        layout: RendererLayout,
        space_id: &str,
        tab_id: u64,
        page: InitialPage<'_>,
        address: &str,
    ) -> Option<Box<dyn BrowserEngine>> {
        let RawWindowHandle::AppKit(parent) = parent else {
            return None;
        };
        if self.address_editor.is_none() {
            let editor = unsafe {
                AddressEditor::new(
                    parent.ns_view.as_ptr(),
                    self.pending_address_action.clone(),
                    self.address_editing.clone(),
                    self.address_labels.clone(),
                    layout,
                )
            };
            editor.set_url(address);
            self.address_editor = Some(editor);
        }
        self.create_browser(&parent, layout, space_id, Some(tab_id), page, true)
    }

    fn create_tab(
        &mut self,
        parent: RawWindowHandle,
        layout: RendererLayout,
        space_id: &str,
        tab_id: u64,
        page: InitialPage<'_>,
    ) -> Option<Box<dyn BrowserEngine>> {
        let RawWindowHandle::AppKit(parent) = parent else {
            return None;
        };
        self.create_browser(&parent, layout, space_id, Some(tab_id), page, false)
    }

    fn open_peek(
        &mut self,
        parent: RawWindowHandle,
        layout: RendererLayout,
        space_id: &str,
        url: &str,
    ) -> Option<Box<dyn BrowserEngine>> {
        let RawWindowHandle::AppKit(raw) = parent else {
            return None;
        };
        if self.peek.is_some() {
            return None;
        }
        let source = self.active_tab?;
        if !self
            .tabs
            .iter()
            .any(|tab| tab.id == source && tab.space_id == space_id)
        {
            return None;
        }
        let initial = InitialPage {
            url,
            scroll_position: None,
            pdf_page: None,
        };
        let engine = self.create_browser(&raw, layout, space_id, None, initial, false)?;
        self.downloads.set_active(None);
        self.close_find();
        for tab in self
            .tabs
            .iter()
            .filter(|tab| tab.id == source || Some(tab.id) == self.second_pane)
        {
            Self::set_tab_visible(tab, false);
        }
        if let Some(peek) = &self.peek {
            Self::set_tab_visible(peek, true);
            if let Some(host) = peek.browser.host() {
                host.set_focus(1);
            }
        }
        self.sync_layout(parent, layout);
        Some(engine)
    }

    fn close_peek(&mut self, show_source: bool) {
        let Some(peek) = self.peek.take() else {
            return;
        };
        let restore_focus = peek.has_page_focus();
        peek.lifetime.close();
        close_embedded_browser(&peek.browser);
        self.runtime_browsers
            .borrow_mut()
            .retain(|browser| browser.identifier() != peek.browser.identifier());
        self.peek_events.borrow_mut().clear();
        self.downloads
            .set_active(self.active_tab.filter(|_| show_source));
        if let Some(source) = self.tabs.iter().find(|tab| Some(tab.id) == self.active_tab) {
            Self::set_tab_visible(source, show_source);
            if show_source
                && restore_focus
                && !self.address_editing.get()
                && let Some(host) = source.browser.host()
            {
                host.set_focus(1);
            }
        }
    }

    fn set_peek_visible(&self, visible: bool) {
        if let Some(peek) = &self.peek {
            Self::set_tab_visible(peek, visible);
        }
    }

    fn drain_peek_events(&self) -> Vec<PeekEvent> {
        std::mem::take(&mut *self.peek_events.borrow_mut())
    }

    fn activate_tab(&mut self, tab_id: u64, show_page: bool, second_pane: Option<(u64, bool)>) {
        self.downloads
            .set_active((show_page && self.peek.is_none()).then_some(tab_id));
        if self.active_tab != Some(tab_id) || !show_page {
            self.close_find();
        }
        if self.focus_after_close != Some(tab_id) {
            self.focus_after_close = None;
        }
        let other_id = second_pane.map(|(id, _)| id);
        if self
            .detached
            .as_ref()
            .is_some_and(|w| w.id == tab_id || Some(w.id) == other_id)
        {
            self.dock_tab();
        }
        let previous = self
            .active_tab
            .filter(|id| *id != tab_id)
            .and_then(|id| self.tabs.iter().find(|tab| tab.id == id));
        let auto_source = previous
            .filter(|previous| {
                show_page
                    && second_pane.is_none()
                    && self.second_pane.is_none()
                    && self.picture_in_picture_activity.can_start_automatically()
                    && self
                        .tabs
                        .iter()
                        .any(|next| next.id == tab_id && next.space_id == previous.space_id)
            })
            .map(|tab| tab.id);
        let focus_page = previous.is_some_and(BrowserTab::has_page_focus);
        for id in [self.active_tab, self.second_pane].into_iter().flatten() {
            if id != tab_id
                && Some(id) != other_id
                && let Some(tab) = self.tabs.iter().find(|tab| tab.id == id)
            {
                Self::set_tab_visible(tab, false);
            }
        }
        if let Some((id, visible)) = second_pane
            && let Some(tab) = self.tabs.iter().find(|tab| tab.id == id)
        {
            Self::set_tab_visible(tab, visible && self.peek.is_none());
        }
        if let Some(tab) = self.tabs.iter().find(|tab| tab.id == tab_id) {
            Self::set_tab_visible(tab, show_page && self.peek.is_none());
            // A cold replacement can be selected before its native view exists.
            let focus_after_close = self.focus_after_close.take().is_some();
            if show_page
                && (focus_page || focus_after_close)
                && !self.address_editing.get()
                && let Some(host) = tab.browser.host()
            {
                host.set_focus(1);
            }
        }
        self.active_tab = Some(tab_id);
        self.second_pane = other_id;
        if let Some(source) = auto_source {
            self.run_picture_in_picture(source, Mode::Automatic);
        }
        if self.address_editing.get()
            && let Some(address) = &self.address_editor
        {
            address.raise();
        }
    }

    fn focused_second_pane(&self) -> Option<u64> {
        let id = self.second_pane?;
        self.tabs
            .iter()
            .find(|tab| tab.id == id && tab.has_page_focus())
            .map(|tab| tab.id)
    }

    fn hide_tab_for_switcher(&mut self) -> bool {
        self.close_find();
        let focused = self
            .tabs
            .iter()
            .find(|tab| Some(tab.id) == self.active_tab)
            .is_some_and(BrowserTab::has_page_focus);
        for tab in self
            .tabs
            .iter()
            .filter(|tab| Some(tab.id) == self.active_tab || Some(tab.id) == self.second_pane)
        {
            Self::set_tab_visible(tab, false);
        }
        focused
    }

    fn restore_tab_focus(&self) {
        if let Some(tab) = self.tabs.iter().find(|tab| Some(tab.id) == self.active_tab)
            && tab.view().is_some_and(|view| !view.isHidden())
            && let Some(host) = tab.browser.host()
        {
            host.set_focus(1);
        }
    }

    fn picture_in_picture(&mut self, tab_id: u64, close_only: bool) {
        let mode = if close_only {
            Mode::Close
        } else {
            Mode::Toggle
        };
        self.run_picture_in_picture(tab_id, mode);
    }

    fn set_automatic_picture_in_picture(&mut self, active: bool) {
        self.picture_in_picture_activity
            .automatic_enabled
            .set(active);
    }

    fn picture_in_picture_source(&self) -> Option<u64> {
        self.picture_in_picture_activity.recent_source.get()
    }

    fn set_page_darkening(&mut self, settings: &PageDarkening) {
        self.page_darkening.replace(settings.clone());
        for tab in self.tabs.iter().chain(self.peek.iter()) {
            tab.darkening
                .refresh(&tab.browser, settings, tab.terminal.presentation());
        }
    }

    fn terminal_view(&self, tab_id: u64) -> Option<TerminalPresentation> {
        let tab = self.tabs.iter().find(|tab| tab.id == tab_id)?;
        tab.terminal.mode(&tab.browser)
    }

    fn set_terminal_view(&self, tab_id: u64, mode: TerminalPresentation) {
        if self.active_tab == Some(tab_id)
            && let Some(tab) = self.tabs.iter().find(|tab| tab.id == tab_id)
        {
            tab.terminal
                .set_mode(&tab.browser, mode, &self.terminal_view_label);
            tab.darkening.refresh(
                &tab.browser,
                &self.page_darkening.borrow(),
                tab.terminal.presentation(),
            );
        }
    }

    fn set_tab_audio_muted(&self, tab_id: u64, muted: bool) -> bool {
        let Some(host) = self
            .tabs
            .iter()
            .find(|tab| tab.id == tab_id)
            .and_then(|tab| tab.browser.host())
        else {
            return false;
        };
        host.set_audio_muted(i32::from(muted));
        (host.is_audio_muted() != 0) == muted
    }

    fn close_tab(
        &mut self,
        tab_id: u64,
        space_id: &str,
        stable_id: &str,
        focus_replacement: Option<u64>,
    ) {
        self.picture_in_picture_activity.closed(tab_id);
        if self.picture_in_picture_activity.recent_source.get() == Some(tab_id) {
            self.picture_in_picture_activity.recent_source.set(None);
        }
        self.tab_events.borrow_mut().push((
            tab_id,
            TabEvent::Closed {
                space_id: space_id.to_owned(),
                stable_id: stable_id.to_owned(),
            },
        ));
        self.remove_browser(tab_id, focus_replacement);
    }

    fn check_tab_activity(&mut self, tab_id: u64, space_id: &str, url: &str) -> TabSuspension {
        let eligible = self
            .tabs
            .iter()
            .find(|tab| tab.id == tab_id && tab.space_id == space_id)
            .filter(|tab| {
                self.active_tab != Some(tab_id)
                    && self.second_pane != Some(tab_id)
                    && self.picture_in_picture_source() != Some(tab_id)
                    && tab.view().is_some_and(|view| view.isHidden())
                    && !tab
                        .terminal
                        .mode(&tab.browser)
                        .is_some_and(|mode| mode != TerminalPresentation::Page)
                    && !self.downloads.holds_tab(tab_id)
                    && !tab.capturing_media.get()
                    && tab.browser.is_loading() == 0
                    && tab.browser.can_go_back() == 0
                    && tab.browser.can_go_forward() == 0
            });
        let Some(tab) = eligible else {
            self.activity_check.take();
            return TabSuspension::Protected;
        };
        let generation = tab.document_generation.get();
        if let Some(check) = self.activity_check.as_ref()
            && check.tab_id == tab_id
            && check.url == url
        {
            let result = if check.document_generation == generation {
                check.result()
            } else {
                ActivityResult::Protected
            };
            if matches!(result, ActivityResult::Pending) {
                return TabSuspension::Checking;
            }
            self.activity_check.take();
            return match result {
                ActivityResult::Idle(scroll) => TabSuspension::Idle(scroll),
                _ => TabSuspension::Protected,
            };
        }
        self.activity_check =
            ActivityCheck::start(&tab.browser, tab_id, url.to_owned(), generation);
        if self.activity_check.is_some() {
            TabSuspension::Checking
        } else {
            TabSuspension::Protected
        }
    }

    fn cancel_tab_activity_check(&mut self) {
        self.activity_check.take();
    }

    fn suspend_tab(&mut self, tab_id: u64, url: &str) {
        self.tab_events.borrow_mut().push((
            tab_id,
            TabEvent::Suspended {
                url: url.to_owned(),
            },
        ));
        self.remove_browser(tab_id, None);
    }

    fn download_rows(&self, space: &str) -> Vec<DownloadRow> {
        self.downloads.rows(space)
    }

    fn cancel_download(&self, space: &str, id: DownloadId) {
        self.downloads.cancel(space, id);
    }

    fn site_permissions(&self, space: &str) -> Option<Vec<crate::renderer_host::SitePermission>> {
        let context = self
            .space_contexts
            .get(space)
            .filter(|s| s.verified.get() == Some(true))?;
        super::permissions::list(&context.context)
    }

    fn reset_permission(&self, space: &str, row: &crate::renderer_host::SitePermission) -> bool {
        self.space_contexts.get(space).is_some_and(|s| {
            s.verified.get() == Some(true) && super::permissions::reset(&s.context, row)
        })
    }

    fn move_to_window(
        &mut self,
        id: u64,
        frame: Option<crate::session_store::WindowFrame>,
        title: &str,
    ) {
        self.dock_tab();
        let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == id) else {
            return;
        };
        tab.leave_fullscreen();
        let Some(view) = tab.view() else { return };
        tab.frame = None;
        self.detached = super::tab_window::TabWindow::open(id, view, frame, title);
        if self.detached.is_some()
            && let Some(host) = tab.browser.host()
        {
            host.set_focus(1);
        }
    }

    fn tab_window(&self) -> Option<crate::session_store::SavedTabWindow> {
        self.detached
            .as_ref()
            .filter(|w| !w.closed())
            .map(|w| w.snapshot())
    }

    fn set_window_origin(&self, id: u64, url: &str) {
        if let Some(window) = self.detached.as_ref().filter(|w| w.id == id) {
            window.update_origin(url);
        }
    }

    fn dock_tab(&mut self) {
        if let Some(window) = self.detached.take() {
            if let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == window.id) {
                tab.leave_fullscreen();
                tab.frame = None;
            }
            window.dock();
        }
    }

    fn poll_tab_window(&mut self) -> bool {
        if self.detached.as_ref().is_some_and(|w| w.closed()) {
            self.dock_tab();
            return true;
        }
        false
    }

    fn hide_main_window(&mut self, window: &Window) -> bool {
        let Some(detached) = self.detached.as_mut().filter(|w| !w.closed()) else {
            return false;
        };
        let Some(main) = super::window_chrome::native_window(window) else {
            return false;
        };
        detached.main_hidden = true;
        main.orderOut(None);
        detached.window.makeKeyAndOrderFront(None);
        true
    }

    fn sync_fullscreen(&self) {
        use objc2_app_kit::NSFullScreenModeAllScreens;
        use objc2_foundation::{NSDictionary, NSNumber};
        for tab in self.pane_tabs() {
            let Some(host) = tab.browser.host() else {
                continue;
            };
            let Some(view) = tab.view() else { continue };
            if host.is_fullscreen() == 0 {
                if view.isInFullScreenMode() {
                    tab.leave_fullscreen();
                    host.set_focus(1);
                }
                continue;
            }
            if view.isInFullScreenMode() {
                continue;
            }
            let Some(window) = view
                .window()
                .filter(|w| w.isKeyWindow() && !view.isHidden())
            else {
                host.exit_fullscreen(0);
                continue;
            };
            let Some(screen) = window.screen() else {
                continue;
            };
            // Only take over the display containing the requesting page.
            let options = NSDictionary::from_slices(
                &[unsafe { NSFullScreenModeAllScreens }],
                &[&*NSNumber::new_bool(false) as &objc2::runtime::AnyObject],
            );
            if unsafe { view.enterFullScreenMode_withOptions(&screen, Some(&options)) } {
                host.set_focus(1);
            } else {
                host.exit_fullscreen(0);
            }
        }
    }

    fn poll_permissions(
        &self,
        window: &Window,
        space: &str,
        name: &str,
        localization: &crate::localization::Localization,
    ) -> bool {
        if !self.permissions.pending() {
            return false;
        }
        let current = self
            .tabs
            .iter()
            .find(|tab| {
                Some(tab.id) == self.active_tab && tab.space_id == space && tab.lifetime.is_open()
            })
            .filter(|tab| {
                tab.view()
                    .is_some_and(|view| !view.isHiddenOrHasHiddenAncestor())
            })
            .map(|tab| (&tab.browser, tab.document_generation.get()));
        self.permissions.poll(
            window,
            current,
            name,
            crate::session_store::is_private_space(space),
            localization,
        );
        !self.permissions.pending()
    }

    fn poll_downloads(&mut self, window: &Window) -> bool {
        self.downloads.present(window);
        let revision = self.downloads.revision();
        if revision == self.download_revision {
            return false;
        }
        self.download_revision = revision;
        self.retire_download_browsers();
        true
    }

    fn blocked_requests(
        &self,
        space: &str,
        site: &str,
    ) -> crate::content_blocking::BlockingSummary {
        self.ad_filters
            .get(space)
            .map(|filter| {
                filter
                    .blocked
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .summary(site)
            })
            .unwrap_or_default()
    }

    fn reset_blocked_requests(
        &self,
        space: &str,
        site: &str,
        scope: crate::content_blocking::ResetScope,
    ) {
        if let Some(filter) = self.ad_filters.get(space) {
            filter
                .blocked
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .reset(site, scope);
        }
    }

    fn set_ad_block_exceptions(&mut self, space_id: &str, exceptions: &SiteExceptions) {
        let shared = self.ad_filters.entry(space_id.to_owned()).or_default();
        *shared
            .exceptions
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = exceptions.clone();
    }

    fn pdf_position(
        &self,
        tab_id: u64,
        url: &str,
        saved: Option<NonZeroU32>,
    ) -> Option<NonZeroU32> {
        match self.tabs.iter().find(|tab| tab.id == tab_id) {
            Some(tab) => tab.pdf_reading.as_ref()?.position_for(url),
            None => saved,
        }
    }

    fn toolbar_color(&self, tab_id: u64) -> Option<u32> {
        self.tabs
            .iter()
            .find(|tab| tab.id == tab_id)?
            .media_monitor
            .as_ref()?
            .toolbar_color()
    }

    fn article_progress(&self, space: &str) -> Vec<(u64, u8)> {
        self.tabs
            .iter()
            .filter(|tab| tab.space_id == space)
            .filter_map(|tab| Some((tab.id, tab.media_monitor.as_ref()?.article_progress()?)))
            .collect()
    }

    fn pdf_cards(&self, space: &str) -> Vec<(u64, PdfCard)> {
        self.tabs
            .iter()
            .filter(|tab| tab.space_id == space)
            .filter_map(|tab| Some((tab.id, tab.media_monitor.as_ref()?.pdf_card()?)))
            .collect()
    }

    fn step_pdf(&self, space: &str, tab_id: u64, document: &str, step: PdfStep) {
        if let Some(tab) = self
            .tabs
            .iter()
            .find(|tab| tab.space_id == space && tab.id == tab_id)
            && let Some(monitor) = &tab.media_monitor
        {
            monitor.step_pdf(&tab.browser, document, step);
        }
    }

    fn media_cards(&self, space: &str) -> Vec<(u64, MediaCard)> {
        self.tabs
            .iter()
            .filter(|tab| tab.space_id == space)
            .filter_map(|tab| Some((tab.id, tab.media_monitor.as_ref()?.snapshot()?)))
            .collect()
    }

    fn control_media(&self, tab_id: u64, document: &str, player: u32, action: MediaAction) {
        if let Some(tab) = self.tabs.iter().find(|tab| tab.id == tab_id)
            && let Some(monitor) = &tab.media_monitor
        {
            monitor.control(&tab.browser, document, player, action);
        }
    }

    fn poll_media(&mut self, space: &str) -> bool {
        self.media_changes
            .get(space)
            .is_some_and(|dirty| dirty.replace(false))
    }

    fn release_space(&mut self, space_id: &str) {
        self.downloads.remove_space(space_id);
        self.retire_download_browsers();
        self.space_contexts.remove(space_id);
        self.context_retry_after.remove(space_id);
        self.ad_filters.remove(space_id);
        self.media_changes.remove(space_id);
    }

    fn update_new_tab_background(&self, space_id: &str, background: u32) {
        let script = CefString::from(new_tab::background_update_script(background).as_str());
        for tab in self.tabs.iter().filter(|tab| tab.space_id == space_id) {
            if let Some(frame) = tab.browser.main_frame()
                && new_tab::is_new_tab_url(&CefString::from(&frame.url()).to_string())
            {
                frame.execute_java_script(Some(&script), None, 0);
            }
        }
    }

    fn space_storage_unavailable(&self, space_id: &str) -> bool {
        self.context_retry_after.contains_key(space_id)
    }

    fn checkpoint_cookies(&self) {
        let now = Instant::now();
        for (space_id, space) in &self.space_contexts {
            if space.expected_cache_path.is_some()
                && space.verified.get() == Some(true)
                && space.cookie_checkpoint.take_due(now)
                && !space
                    .context
                    .cookie_manager(None)
                    .is_some_and(|cookies| cookies.flush_store(None) != 0)
            {
                diagnostics::event(&format!("space.cookies.checkpoint_failed id={space_id}"));
            }
        }
    }

    fn sample_terminal_view(&self) {
        if self.peek.is_some() {
            return;
        }
        if let Some(tab) = self.tabs.iter().find(|tab| Some(tab.id) == self.active_tab)
            && tab.view().is_some_and(|view| !view.isHidden())
        {
            tab.terminal.sample(&tab.browser);
        }
    }

    fn sample_page_scroll(&self) {
        for tab in self.pane_tabs() {
            if tab.view().is_some_and(|view| !view.isHidden()) {
                tab.sample_scroll();
            }
        }
    }

    fn page_scroll_pending(&self) -> bool {
        self.pane_tabs()
            .filter_map(|tab| tab.scroll.as_ref())
            .any(|scroll| scroll.sample_pending())
    }

    fn scroll_position(
        &self,
        tab_id: u64,
        url: &str,
        saved: Option<ScrollPosition>,
    ) -> Option<ScrollPosition> {
        match self.tabs.iter().find(|tab| tab.id == tab_id) {
            Some(tab) => tab
                .scroll
                .as_ref()
                .and_then(|scroll| scroll.position_for(url)),
            None => saved,
        }
    }

    fn sync_layout(&mut self, _: RawWindowHandle, layout: RendererLayout) {
        if let Some(search) = &self.native_find {
            search.update(layout.page_top);
        }
        let restore_page_focus = self
            .address_editor
            .as_ref()
            .is_some_and(|address| address.update_layout(layout));
        let active = self.active_tab;
        let second_pane = self.second_pane;
        let restore_focus = restore_page_focus
            && !self
                .native_find
                .as_ref()
                .is_some_and(NativeFind::is_visible)
            && self.peek.is_none();
        for tab in self
            .tabs
            .iter_mut()
            .filter(|tab| Some(tab.id) == active || Some(tab.id) == second_pane)
        {
            Self::resize_browser(tab, layout, false, restore_focus && Some(tab.id) == active);
        }
        if let Some(peek) = &mut self.peek {
            Self::resize_browser(peek, layout, true, false);
        }
    }

    fn refresh_address_candidates(&self, candidates: Vec<AddressCandidate>) {
        if let Some(editor) = &self.address_editor {
            editor.refresh_candidates(candidates, false);
        }
    }

    fn zoom_page(&self, command: crate::renderer_host::PageZoom) {
        use crate::renderer_host::PageZoom;
        let command = match command {
            PageZoom::In => cef::ZoomCommand::IN,
            PageZoom::Out => cef::ZoomCommand::OUT,
            PageZoom::Reset => cef::ZoomCommand::RESET,
        };
        // Chromium scopes its host zoom map to the browser's request context.
        let target = self
            .peek
            .as_ref()
            .or_else(|| self.tabs.iter().find(|tab| Some(tab.id) == self.active_tab));
        if let Some(host) = target.and_then(|tab| tab.browser.host())
            && host.can_zoom(command) != 0
        {
            host.zoom(command);
        }
    }

    fn set_search_engine(&mut self, engine: crate::address_input::SearchEngine) {
        self.address_labels.engine = engine;
        if let Some(editor) = &self.address_editor {
            editor.set_search_engine(engine);
        }
    }

    fn focus_address(&self, candidates: Vec<AddressCandidate>, tabs_only: bool) {
        if let Some(address) = &self.address_editor {
            address.focus(candidates, tabs_only);
        } else {
            diagnostics::event("address.focus.renderer_unavailable");
        }
    }

    fn address_extra_rows(&self) -> usize {
        self.address_editor
            .as_ref()
            .map_or(0, AddressEditor::extra_rows)
    }

    fn focus_find(&mut self, parent: RawWindowHandle, page_top: f32) {
        let RawWindowHandle::AppKit(parent) = parent else {
            return;
        };
        let Some(tab) = self.tabs.iter().find(|tab| Some(tab.id) == self.active_tab) else {
            return;
        };
        let mtm = objc2::MainThreadMarker::new().expect("Find controls require the main thread");
        let search = self.native_find.get_or_insert_with(|| unsafe {
            NativeFind::new(
                parent.ns_view.as_ptr(),
                self.find_session.clone(),
                &self.find_labels,
                mtm,
            )
        });
        search.focus(&tab.browser, page_top);
    }

    fn step_find(&self, forward: bool) {
        if let Some(search) = &self.native_find {
            search.step(forward);
        }
    }

    fn close_find(&self) {
        if let Some(search) = &self.native_find {
            search.close();
        }
    }

    fn set_address(&self, url: &str) {
        if let Some(address) = &self.address_editor {
            address.set_url(url);
        }
    }

    fn begin_window_drag(&self, window: &Window, cx: &mut App) {
        super::window_chrome::begin_drag(window, cx);
    }

    fn detach_session(&mut self) {
        self.dock_tab();
        self.close_peek(false);
        self.close_find();
        self.native_find.take();
        self.address_editor.take();
        for tab in &self.tabs {
            Self::set_tab_visible(tab, false);
            tab.lifetime.close();
        }
        // The lifecycle task keeps its own browser references until close callbacks finish.
        self.tabs.clear();
        self.downloads.reset();
        self.download_browsers.clear();
        self.space_contexts.clear();
        self.context_retry_after.clear();
        self.active_tab = None;
        self.second_pane = None;
        self.focus_after_close = None;
    }
}

#[cfg(test)]
mod tests {
    use super::{CookieCheckpoint, matches_cache_path};
    use std::{
        fs,
        time::{Duration, Instant},
    };

    #[test]
    fn cookie_checkpoints_coalesce_navigations_and_keep_an_idle_interval() {
        let start = Instant::now();
        let checkpoints = CookieCheckpoint::new(start);
        assert!(!checkpoints.take_due(start + Duration::from_millis(500)));

        checkpoints.navigation_finished.set(true);
        assert!(checkpoints.take_due(start + Duration::from_millis(500)));
        assert!(!checkpoints.take_due(start + Duration::from_secs(1)));

        checkpoints.navigation_finished.set(true);
        assert!(!checkpoints.take_due(start + Duration::from_secs(1)));
        assert!(checkpoints.take_due(start + Duration::from_millis(1500)));
        assert!(!checkpoints.take_due(start + Duration::from_secs(6)));
        assert!(checkpoints.take_due(start + Duration::from_millis(6500)));
    }

    #[test]
    fn a_space_context_must_use_its_own_persistent_cache() {
        let root =
            std::env::temp_dir().join(format!("watra-context-test-{}", uuid::Uuid::new_v4()));
        let expected = root.join("space-a");
        let unexpected = root.join("space-b");
        fs::create_dir_all(&expected).unwrap();
        fs::create_dir(&unexpected).unwrap();
        assert!(matches_cache_path(
            Some(&expected),
            expected.to_str().unwrap()
        ));
        assert!(!matches_cache_path(
            Some(&expected),
            unexpected.to_str().unwrap()
        ));
        assert!(!matches_cache_path(Some(&expected), ""));
        assert!(matches_cache_path(None, ""));
        assert!(!matches_cache_path(None, unexpected.to_str().unwrap()));
        fs::remove_dir_all(root).unwrap();
        assert!(!matches_cache_path(
            Some(&expected),
            expected.to_str().unwrap()
        ));
    }

    #[test]
    fn rejects_a_cache_replaced_with_an_alias_during_context_initialization() {
        let root =
            std::env::temp_dir().join(format!("watra-context-test-{}", uuid::Uuid::new_v4()));
        let expected = root.join("space-a");
        let unrelated = root.join("space-b");
        fs::create_dir_all(&unrelated).unwrap();
        std::os::unix::fs::symlink(&unrelated, &expected).unwrap();

        assert!(!matches_cache_path(
            Some(&expected),
            expected.to_str().unwrap()
        ));
        fs::remove_dir_all(root).unwrap();
    }
}
