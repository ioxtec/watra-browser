use std::{cell::RefCell, rc::Rc};
use watra_core::BrowserCore;
use watra_engine_api::{BrowserEngine, PageEvent};

/// Shared active session; concrete renderers are selected by the composition root.
pub(crate) type NavigationCore = Rc<RefCell<Option<BrowserCore<Box<dyn BrowserEngine>>>>>;

/// Delivers engine-neutral page events to the shell without nesting CEF callbacks.
pub(crate) type PageEventQueue = Rc<RefCell<Vec<(u64, PageEvent)>>>;
