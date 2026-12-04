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
    created: Cell<usize>,
    closed: Cell<usize>,
}

impl BrowserTracker {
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
