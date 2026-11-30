// CEF child views are hosted and resized through the AppKit FFI.
#![allow(unsafe_code)]

use crate::{
    browser_session::PageEventQueue,
    browser_shell::{FaviconStore, effective_sidebar_width},
    diagnostics,
    platform::macos::address_editor::{AddressEditor, AddressLabels},
    renderer_host::{RendererHost, RendererLayout},
    session_store::SessionStore,
};
use ::cef::{
    Browser, CefString, ImplBrowser, ImplBrowserHost, ImplRequestContext,
    ImplRequestContextHandler, RequestContextHandler, WrapRequestContextHandler,
};
use cef::rc::Rc as _;
use cocoa::{
    appkit::{NSColor, NSEvent, NSView, NSViewHeightSizable, NSViewWidthSizable, NSWindow},
    base::id,
    foundation::{NSPoint, NSSize},
};
use gpui::{App, Window};
use raw_window_handle::{AppKitWindowHandle, RawWindowHandle};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    path::{Path, PathBuf},
    rc::Rc,
};
use watra_engine_api::BrowserEngine;
use watra_engine_cef::{CefEngine, LiveCefBrowser, create_client};

struct BrowserTab {
    id: u64,
    browser: Browser,
    frame: Option<(f64, f64, f64)>,
    is_open: Rc<Cell<bool>>,
}

struct SpaceRequestContext {
    context: cef::RequestContext,
    ready: Rc<Cell<bool>>,
    expected_cache_path: PathBuf,
    verified: Cell<Option<bool>>,
}

impl SpaceRequestContext {
    fn usable<'a>(
        &self,
        space_id: &str,
        peers: impl Iterator<Item = &'a SpaceRequestContext>,
    ) -> Option<cef::RequestContext> {
        if !self.ready.get() {
            return None;
        }
        let valid = self.verified.get().unwrap_or_else(|| {
            let actual = CefString::from(&self.context.cache_path()).to_string();
            let valid = self.context.is_global() == 0
                && same_cache_path(&self.expected_cache_path, &actual)
                && peers
                    .filter(|peer| peer.verified.get() == Some(true))
                    .all(|peer| {
                        self.context
                            .is_sharing_with(Some(&mut peer.context.clone()))
                            == 0
                    });
            if !valid {
                diagnostics::event(&format!("space.context.storage_mismatch id={space_id}"));
            } else {
                diagnostics::event(&format!("space.context.isolated id={space_id}"));
            }
            self.verified.set(Some(valid));
            valid
        });
        valid.then(|| self.context.clone())
    }
}

fn same_cache_path(expected: &Path, actual: &str) -> bool {
    if actual.is_empty() {
        return false;
    }
    let actual = Path::new(actual);
    let expected = expected
        .canonicalize()
        .unwrap_or_else(|_| expected.to_owned());
    let actual = actual.canonicalize().unwrap_or_else(|_| actual.to_owned());
    expected == actual
}

cef::wrap_request_context_handler! {
    struct SpaceContextHandler {
        ready: Rc<Cell<bool>>,
    }

    impl RequestContextHandler {
        fn on_request_context_initialized(&self, _context: Option<&mut cef::RequestContext>) {
            self.ready.set(true);
        }
    }
}

pub(crate) struct CefRendererHost {
    tabs: Vec<BrowserTab>,
    active_tab: Option<u64>,
    address_editor: Option<AddressEditor>,
    runtime_browsers: Rc<RefCell<Vec<Browser>>>,
    browsers_created: Rc<Cell<usize>>,
    browsers_closed: Rc<Cell<usize>>,
    favicons: FaviconStore,
    favicon_revision: Rc<Cell<usize>>,
    pending_address_navigation: Rc<RefCell<Option<String>>>,
    address_editing: Rc<Cell<bool>>,
    address_labels: AddressLabels,
    page_events: PageEventQueue,
    profile_cache_root: PathBuf,
    space_contexts: HashMap<String, SpaceRequestContext>,
}

/// Dependencies shared with the application lifecycle and native address editor.
pub(crate) struct CefRendererDependencies {
    pub(crate) runtime_browsers: Rc<RefCell<Vec<Browser>>>,
    pub(crate) browsers_created: Rc<Cell<usize>>,
    pub(crate) browsers_closed: Rc<Cell<usize>>,
    pub(crate) pending_address_navigation: Rc<RefCell<Option<String>>>,
    pub(crate) address_editing: Rc<Cell<bool>>,
    pub(crate) favicons: FaviconStore,
    pub(crate) favicon_revision: Rc<Cell<usize>>,
    pub(crate) address_labels: AddressLabels,
    pub(crate) page_events: PageEventQueue,
    pub(crate) profile_cache_root: PathBuf,
}

impl CefRendererHost {
    pub(crate) fn new(dependencies: CefRendererDependencies) -> Self {
        Self {
            tabs: Vec::new(),
            active_tab: None,
            address_editor: None,
            runtime_browsers: dependencies.runtime_browsers,
            browsers_created: dependencies.browsers_created,
            browsers_closed: dependencies.browsers_closed,
            favicons: dependencies.favicons,
            favicon_revision: dependencies.favicon_revision,
            pending_address_navigation: dependencies.pending_address_navigation,
            address_editing: dependencies.address_editing,
            address_labels: dependencies.address_labels,
            page_events: dependencies.page_events,
            profile_cache_root: dependencies.profile_cache_root,
            space_contexts: HashMap::new(),
        }
    }

    fn context_for_space(&mut self, space_id: &str) -> Option<cef::RequestContext> {
        // CEF initializes a new disk-backed context asynchronously. The shell
        // retries browser creation after this handler reports readiness.
        if let Some(context) = self.space_contexts.get(space_id) {
            return context.usable(
                space_id,
                self.space_contexts
                    .iter()
                    .filter_map(|(id, peer)| (id != space_id).then_some(peer)),
            );
        }
        let cache_path = match SessionStore::space_cache_path(&self.profile_cache_root, space_id) {
            Ok(path) => path,
            Err(error) => {
                diagnostics::event(&format!("space.cache.failed={error}"));
                return None;
            }
        };
        let settings = cef::RequestContextSettings {
            cache_path: cef::CefString::from(cache_path.to_string_lossy().as_ref()),
            persist_session_cookies: 1,
            ..Default::default()
        };
        let ready = Rc::new(Cell::new(false));
        let mut handler = SpaceContextHandler::new(ready.clone());
        let context = cef::request_context_create_context(Some(&settings), Some(&mut handler))?;
        diagnostics::event(&format!("space.context.created id={space_id}"));
        self.space_contexts.insert(
            space_id.to_owned(),
            SpaceRequestContext {
                context,
                ready,
                expected_cache_path: cache_path,
                verified: Cell::new(None),
            },
        );
        // Reuse the same readiness and isolation checks even if CEF initializes inline.
        self.context_for_space(space_id)
    }

    fn create_browser(
        &mut self,
        parent: &AppKitWindowHandle,
        layout: RendererLayout,
        space_id: &str,
        tab_id: u64,
        initial_url: &str,
    ) -> Option<Box<dyn BrowserEngine>> {
        let native_window = unsafe { (parent.ns_view.as_ptr() as id).window() };
        if !native_window.is_null() {
            unsafe {
                let background = NSColor::colorWithSRGBRed_green_blue_alpha_(
                    cocoa::base::nil,
                    32. / 255.,
                    35. / 255.,
                    40. / 255.,
                    1.,
                );
                native_window.setBackgroundColor_(background);
            }
        }

        let content_left = if layout.sidebar_open {
            layout.sidebar_width + 1.
        } else {
            0.
        };
        let content_top = 70.;
        let info = cef::WindowInfo {
            runtime_style: cef::RuntimeStyle::ALLOY,
            ..Default::default()
        }
        .set_as_child(
            parent.ns_view.as_ptr().cast(),
            &cef::Rect {
                x: content_left as i32 + 8,
                y: 8,
                width: (layout.viewport_width - content_left - 16.).max(1.) as i32,
                height: (layout.viewport_height - content_top).max(1.) as i32,
            },
        );
        let is_open = Rc::new(Cell::new(true));
        let favicon_store = self.favicons.clone();
        let favicon_revision = self.favicon_revision.clone();
        let favicon_open = is_open.clone();
        let favicon_clear_store = self.favicons.clone();
        let favicon_clear_revision = self.favicon_revision.clone();
        let favicon_clear_open = is_open.clone();
        let page_events = self.page_events.clone();
        let events_open = is_open.clone();
        let mut client = create_client(
            self.browsers_closed.clone(),
            is_open.clone(),
            Rc::new(move |bytes| {
                if !favicon_open.get() || bytes.is_empty() {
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
                if favicon_clear_open.get()
                    && favicon_clear_store.borrow_mut().remove(&tab_id).is_some()
                {
                    favicon_clear_revision.set(favicon_clear_revision.get().wrapping_add(1));
                }
            }),
            Rc::new(|message| diagnostics::event(&message)),
            Rc::new(move |event| {
                if events_open.get() {
                    page_events.borrow_mut().push((tab_id, event));
                }
            }),
        );
        let mut request_context = self.context_for_space(space_id)?;
        let browser = cef::browser_host_create_browser_sync(
            Some(&info),
            Some(&mut client),
            Some(&cef::CefString::from(initial_url)),
            Some(&cef::BrowserSettings::default()),
            None,
            Some(&mut request_context),
        );
        let Some(browser) = browser else {
            diagnostics::event("cef.browser.create_failed");
            return None;
        };

        self.browsers_created.set(self.browsers_created.get() + 1);
        self.runtime_browsers.borrow_mut().push(browser.clone());
        self.tabs.push(BrowserTab {
            id: tab_id,
            browser: browser.clone(),
            frame: None,
            is_open,
        });
        self.activate_tab(tab_id);
        if self.address_editor.is_none() {
            self.address_editor = Some(unsafe {
                AddressEditor::new(
                    parent.ns_view.as_ptr(),
                    self.pending_address_navigation.clone(),
                    self.address_editing.clone(),
                    self.address_labels.clone(),
                    layout,
                )
            });
        }
        eprintln!("CEF browser created for tab {tab_id}");
        diagnostics::event("cef.browser.created");
        Some(Box::new(CefEngine::new(LiveCefBrowser::new(browser))))
    }

    fn set_tab_visible(tab: &BrowserTab, visible: bool) {
        if let Some(host) = tab.browser.host() {
            let view = host.window_handle() as id;
            if !view.is_null() {
                let native_view = unsafe { &*view.cast::<objc2_app_kit::NSView>() };
                native_view.setHidden(!visible);
            }
        }
    }
}

impl RendererHost for CefRendererHost {
    fn initialize(
        &mut self,
        parent: RawWindowHandle,
        layout: RendererLayout,
        space_id: &str,
        tab_id: u64,
        initial_url: &str,
    ) -> Option<Box<dyn BrowserEngine>> {
        let RawWindowHandle::AppKit(parent) = parent else {
            return None;
        };
        self.create_browser(&parent, layout, space_id, tab_id, initial_url)
    }

    fn create_tab(
        &mut self,
        parent: RawWindowHandle,
        layout: RendererLayout,
        space_id: &str,
        tab_id: u64,
        initial_url: &str,
    ) -> Option<Box<dyn BrowserEngine>> {
        let RawWindowHandle::AppKit(parent) = parent else {
            return None;
        };
        self.create_browser(&parent, layout, space_id, tab_id, initial_url)
    }

    fn activate_tab(&mut self, tab_id: u64) {
        for tab in &self.tabs {
            Self::set_tab_visible(tab, tab.id == tab_id);
        }
        self.active_tab = Some(tab_id);
    }

    fn close_tab(&mut self, tab_id: u64) {
        let Some(index) = self.tabs.iter().position(|tab| tab.id == tab_id) else {
            return;
        };
        let tab = self.tabs.remove(index);
        tab.is_open.set(false);
        if let Some(host) = tab.browser.host() {
            let view = unsafe {
                objc2::rc::Retained::<objc2_app_kit::NSView>::retain(host.window_handle().cast())
            };
            host.close_browser(1);
            if let Some(view) = view {
                view.removeFromSuperview();
            }
        }
        self.runtime_browsers
            .borrow_mut()
            .retain(|browser| browser.identifier() != tab.browser.identifier());
        if self.active_tab == Some(tab_id) {
            self.active_tab = None;
        }
    }

    fn sync_layout(&mut self, _: RawWindowHandle, layout: RendererLayout) {
        if let Some(address) = &self.address_editor {
            address.update_layout(layout);
        }
        let Some(tab) = self
            .tabs
            .iter_mut()
            .find(|tab| Some(tab.id) == self.active_tab)
        else {
            return;
        };
        let Some(host) = tab.browser.host() else {
            return;
        };
        let view = host.window_handle() as id;
        if view.is_null() {
            return;
        }
        let native_view = unsafe { &*view.cast::<objc2_app_kit::NSView>() };
        let Some(parent) = (unsafe { native_view.superview() }) else {
            return;
        };
        let bounds = parent.bounds();
        let sidebar_width = effective_sidebar_width(
            layout.sidebar_open,
            layout.sidebar_width,
            bounds.size.width as f32,
        );
        let content_left = if layout.sidebar_open {
            sidebar_width + 1.
        } else {
            0.
        };
        let content_top = 70.;
        let frame = (
            (content_left + 8.) as f64,
            (bounds.size.width - content_left as f64 - 16.).max(1.),
            (bounds.size.height - content_top).max(1.),
        );
        if tab.frame == Some(frame) {
            return;
        }
        unsafe {
            view.setAutoresizingMask_(NSViewWidthSizable | NSViewHeightSizable);
            view.setFrameOrigin(NSPoint::new(frame.0, 8.));
            view.setFrameSize(NSSize::new(frame.1, frame.2));
            native_view.setWantsLayer(true);
            if let Some(layer) = native_view.layer() {
                let _: () = objc2::msg_send![&*layer, setCornerRadius: 8.0_f64];
                layer.setMasksToBounds(true);
            }
        }
        tab.frame = Some(frame);
    }

    fn focus_address(&self) {
        if let Some(address) = &self.address_editor {
            address.update_frame();
            address.focus();
        } else {
            diagnostics::event("address.focus.renderer_unavailable");
        }
    }

    fn set_address(&self, url: &str) {
        if let Some(address) = &self.address_editor {
            address.set_url(url);
        }
    }

    fn can_start_window_drag(&self, x: f32, y: f32, viewport_width: f32) -> bool {
        let address_right = viewport_width - 52.;
        x >= 100.
            && y >= 8.
            && x <= viewport_width - 8.
            && !((249. ..=address_right).contains(&x) && (13. ..=43.).contains(&y))
    }

    fn begin_window_drag(&self, window: &Window, cx: &mut App) {
        super::window_chrome::begin_drag(window, cx);
    }

    fn detach_session(&mut self) {
        self.address_editor.take();
        for tab in &self.tabs {
            Self::set_tab_visible(tab, false);
            tab.is_open.set(false);
        }
        // The lifecycle task keeps its own browser references until close callbacks finish.
        self.tabs.clear();
        self.space_contexts.clear();
        self.active_tab = None;
    }
}

#[cfg(test)]
mod tests {
    use super::same_cache_path;
    use std::path::Path;

    #[test]
    fn a_space_context_must_use_its_own_persistent_cache() {
        let expected = Path::new("/tmp/watra/profile/space-a");
        assert!(same_cache_path(expected, "/tmp/watra/profile/space-a"));
        assert!(!same_cache_path(expected, "/tmp/watra/profile/space-b"));
        assert!(!same_cache_path(expected, ""));
    }
}
