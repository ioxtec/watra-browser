use cef::rc::Rc as _;
use cef::{
    Browser, ImplBrowser, ImplBrowserHost, ImplLifeSpanHandler, LifeSpanHandler,
    WrapLifeSpanHandler,
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

/// Counts all CEF browsers so the host can pump until every native close finishes.
#[derive(Default)]
pub struct BrowserTracker {
    #[cfg(target_os = "macos")]
    hide_popups: bool,
    created: Cell<usize>,
    closed: Cell<usize>,
}

impl BrowserTracker {
    #[cfg(target_os = "macos")]
    pub fn with_hidden_popups() -> Self {
        Self {
            hide_popups: true,
            ..Self::default()
        }
    }

    pub fn counts(&self) -> (usize, usize) {
        (self.created.get(), self.closed.get())
    }
}

/// Auxiliary windows inherit the opener's client and must close with its tab.
pub struct TabLifetime {
    tracker: Rc<BrowserTracker>,
    open: Cell<bool>,
    popups: RefCell<Vec<Browser>>,
}

impl TabLifetime {
    pub fn new(tracker: Rc<BrowserTracker>) -> Self {
        Self {
            tracker,
            open: Cell::new(true),
            popups: RefCell::new(Vec::new()),
        }
    }

    pub fn is_open(&self) -> bool {
        self.open.get()
    }

    pub fn close(&self) {
        if self.open.replace(false) {
            let popups = self.popups.borrow().clone();
            for popup in popups {
                close_popup(&popup);
            }
        }
    }
}

fn close_popup(browser: &Browser) {
    if let Some(host) = browser.host() {
        host.close_browser(1);
    }
}

pub(super) fn handler(lifetime: Rc<TabLifetime>) -> LifeSpanHandler {
    BrowserLifetime::new(lifetime)
}

cef::wrap_life_span_handler! {
    struct BrowserLifetime {
        lifetime: Rc<TabLifetime>,
    }
    impl LifeSpanHandler {
        #[cfg(target_os = "macos")]
        fn on_before_popup(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut cef::Frame>,
            _popup_id: i32,
            _target_url: Option<&cef::CefString>,
            _target_frame_name: Option<&cef::CefString>,
            _target_disposition: cef::WindowOpenDisposition,
            _user_gesture: i32,
            _popup_features: Option<&cef::PopupFeatures>,
            window_info: Option<&mut cef::WindowInfo>,
            _client: Option<&mut Option<cef::Client>>,
            _settings: Option<&mut cef::BrowserSettings>,
            _extra_info: Option<&mut Option<cef::DictionaryValue>>,
            _no_javascript_access: Option<&mut i32>,
        ) -> i32 {
            if self.lifetime.tracker.hide_popups {
                let Some(info) = window_info else { return 1; };
                info.hidden = 1;
            }
            0
        }

        fn on_after_created(&self, browser: Option<&mut Browser>) {
            let Some(browser) = browser else { return; };
            let tracker = &self.lifetime.tracker;
            tracker.created.set(tracker.created.get() + 1);
            if browser.is_popup() != 0 {
                self.lifetime.popups.borrow_mut().push(browser.clone());
                if !self.lifetime.is_open() {
                    close_popup(browser);
                }
            }
        }

        fn do_close(&self, browser: Option<&mut Browser>) -> i32 {
            // Watra removes its tab view itself. CEF's default would close the shared window.
            i32::from(!self.lifetime.is_open() && browser.is_some_and(|browser| browser.is_popup() == 0))
        }

        fn on_before_close(&self, browser: Option<&mut Browser>) {
            let Some(browser) = browser else { return; };
            let tracker = &self.lifetime.tracker;
            tracker.closed.set(tracker.closed.get() + 1);
            if browser.is_popup() != 0 {
                let id = browser.identifier();
                self.lifetime.popups.borrow_mut().retain(|popup| popup.identifier() != id);
            }
        }
    }
}
