use std::{cell::RefCell, rc::Rc};
use watra_core::BrowserCore;
use watra_engine_api::{BrowserEngine, PageEvent};

/// Shared active session; concrete renderers are selected by the composition root.
pub(crate) type NavigationCore = Rc<RefCell<Option<BrowserCore<Box<dyn BrowserEngine>>>>>;

pub(crate) enum TabEvent {
    Page(PageEvent),
    Closed { space_id: String, stable_id: String },
    Suspended { url: String },
}

/// Delivers tab lifecycle and page events without nesting CEF callbacks.
pub(crate) type TabEventQueue = Rc<RefCell<Vec<(u64, TabEvent)>>>;
