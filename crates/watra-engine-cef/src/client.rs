use cef::rc::Rc as _;
use cef::{
    Client, FindHandler, ImplBrowser, ImplClient, ImplFindHandler, ImplLifeSpanHandler,
    LifeSpanHandler, WrapClient, WrapFindHandler, WrapLifeSpanHandler,
};
use cef::{ImplFrame, ImplLoadHandler, LoadHandler, WrapLoadHandler};
use std::{cell::Cell, rc::Rc};

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct FindResult {
    pub browser_id: i32,
    pub request_id: i32,
    pub count: i32,
    pub ordinal: i32,
}

pub enum FindEvent {
    Result(FindResult),
    DocumentChanged { browser_id: i32 },
}

cef::wrap_find_handler! {
    struct FindResults { report: Rc<dyn Fn(FindEvent)> }
    impl FindHandler {
        fn on_find_result(
            &self,
            browser: Option<&mut cef::Browser>,
            request_id: i32,
            count: i32,
            _selection: Option<&cef::Rect>,
            ordinal: i32,
            final_update: i32,
        ) {
            if let Some(browser) = browser && browser.is_popup() == 0 && final_update != 0 {
                (self.report)(FindEvent::Result(FindResult {
                    browser_id: browser.identifier(), request_id, count, ordinal,
                }));
            }
        }
    }
}

cef::wrap_life_span_handler! {
    struct BrowserLifetime { closed: Rc<Cell<usize>> }
    impl LifeSpanHandler {
        fn on_before_close(&self, _browser: Option<&mut cef::Browser>) {
            self.closed.set(self.closed.get() + 1);
        }
    }
}

cef::wrap_client! {
    struct BrowserClient { closed: Rc<Cell<usize>>, find: Rc<dyn Fn(FindEvent)> }
    impl Client {
        fn life_span_handler(&self) -> Option<cef::LifeSpanHandler> {
            Some(BrowserLifetime::new(self.closed.clone()))
        }
        fn load_handler(&self) -> Option<LoadHandler> { Some(PageLoad::new(self.find.clone())) }
        fn find_handler(&self) -> Option<FindHandler> { Some(FindResults::new(self.find.clone())) }
    }
}

/// Creates a CEF client with lifetime tracking, page appearance and find events.
pub fn create_client(closed: Rc<Cell<usize>>, find: Rc<dyn Fn(FindEvent)>) -> cef::Client {
    BrowserClient::new(closed, find)
}

cef::wrap_load_handler! {
    struct PageLoad { find: Rc<dyn Fn(FindEvent)> }
    impl LoadHandler {
        fn on_load_start(
            &self,
            browser: Option<&mut cef::Browser>,
            frame: Option<&mut cef::Frame>,
            _transition: cef::TransitionType,
        ) {
            if let Some(browser) = browser
                && browser.is_popup() == 0
                && frame.is_some_and(|frame| frame.is_main() != 0)
            {
                (self.find)(FindEvent::DocumentChanged { browser_id: browser.identifier() });
            }
        }

        fn on_load_end(&self, _browser: Option<&mut cef::Browser>, frame: Option<&mut cef::Frame>, _status: i32) {
            if let Some(frame) = frame && frame.is_main() != 0 {
                // Only style scrollbar chrome; page layout and scrolling remain native.
                let script = r#"(() => {
                    if (document.getElementById('watra-scrollbar-style')) return;
                    const style = document.createElement('style');
                    style.id = 'watra-scrollbar-style';
                    style.textContent = '::-webkit-scrollbar{background:transparent}::-webkit-scrollbar-track{background:transparent}html{scrollbar-color:rgba(130,130,130,.65) transparent}';
                    document.documentElement.appendChild(style);
                })()"#;
                frame.execute_java_script(Some(&cef::CefString::from(script)), None, 0);
            }
        }
    }
}
