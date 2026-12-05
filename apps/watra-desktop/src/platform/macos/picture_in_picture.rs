use crate::diagnostics;
use cef::rc::Rc as _;
use cef::{
    Browser, CefString, DevToolsMessageObserver, ImplBrowser, ImplBrowserHost,
    ImplDevToolsMessageObserver, ImplDictionaryValue, ImplFrame, Registration,
    WrapDevToolsMessageObserver,
};
use serde_json::Value;
use std::{cell::Cell, rc::Rc};

#[derive(Clone, Copy)]
enum Step {
    FrameTree,
    IsolatedWorld,
    Toggle,
}

pub(super) fn run(
    browser: &Browser,
    tab_id: u64,
    source_tab: Rc<Cell<Option<u64>>>,
    close_only: bool,
) -> Option<Registration> {
    let host = browser.host()?;
    let frame = browser.main_frame()?;
    let url = CefString::from(&frame.url()).to_string();
    if !url::Url::parse(&url).is_ok_and(|url| matches!(url.scheme(), "http" | "https")) {
        return None;
    }
    let pending = Rc::new(Cell::new(None));
    let mut observer = PictureInPicture::new(url, pending.clone(), tab_id, source_tab, close_only);
    let registration = host.add_dev_tools_message_observer(Some(&mut observer))?;
    let id = host.execute_dev_tools_method(0, Some(&CefString::from("Page.getFrameTree")), None);
    if id == 0 {
        return None;
    }
    pending.set(Some((id, Step::FrameTree)));
    Some(registration)
}

cef::wrap_dev_tools_message_observer! {
    struct PictureInPicture {
        url: String,
        pending: Rc<Cell<Option<(i32, Step)>>>,
        tab_id: u64,
        source_tab: Rc<Cell<Option<u64>>>,
        close_only: bool,
    }
    impl DevToolsMessageObserver {
        fn on_dev_tools_method_result(
            &self,
            browser: Option<&mut Browser>,
            message_id: i32,
            success: i32,
            result: Option<&[u8]>,
        ) {
            let Some((expected, step)) = self.pending.get() else { return; };
            if expected != message_id {
                return;
            }
            self.pending.set(None);
            if let Some(browser) = browser
                && success != 0
                && browser.main_frame().is_some_and(|frame| CefString::from(&frame.url()).to_string() == self.url)
                && let Some(result) = result.filter(|bytes| bytes.len() < 1024 * 1024)
                && let Ok(result) = serde_json::from_slice::<Value>(result)
            {
                self.advance(browser, step, &result);
            }
        }

        fn on_dev_tools_agent_detached(&self, _browser: Option<&mut Browser>) {
            self.pending.set(None);
        }
    }
}

impl PictureInPicture {
    fn send(
        &self,
        browser: &Browser,
        step: Step,
        method: &str,
        params: Option<&mut cef::DictionaryValue>,
    ) -> Option<()> {
        let id =
            browser
                .host()?
                .execute_dev_tools_method(0, Some(&CefString::from(method)), params);
        if id == 0 {
            return None;
        }
        self.pending.set(Some((id, step)));
        Some(())
    }

    fn advance(&self, browser: &Browser, step: Step, result: &Value) -> Option<()> {
        match step {
            Step::FrameTree => {
                let frame = &result["frameTree"]["frame"];
                if Some(frame["url"].as_str()?) != self.url.split('#').next() {
                    return None;
                }
                let frame_id = frame["id"].as_str()?;
                let mut params = cef::dictionary_value_create()?;
                params.set_string(
                    Some(&CefString::from("frameId")),
                    Some(&CefString::from(frame_id)),
                );
                params.set_string(
                    Some(&CefString::from("worldName")),
                    Some(&CefString::from("watra-picture-in-picture")),
                );
                self.send(
                    browser,
                    Step::IsolatedWorld,
                    "Page.createIsolatedWorld",
                    Some(&mut params),
                )
            }
            Step::IsolatedWorld => {
                let context = i32::try_from(result["executionContextId"].as_i64()?).ok()?;
                let mut params = cef::dictionary_value_create()?;
                params.set_int(Some(&CefString::from("contextId")), context);
                let expression = format!(
                    "({})({})",
                    include_str!("toggle_picture_in_picture.js"),
                    self.close_only,
                );
                params.set_string(
                    Some(&CefString::from("expression")),
                    Some(&CefString::from(expression.as_str())),
                );
                // Opening requires user activation from Watra's native menu.
                params.set_bool(
                    Some(&CefString::from("userGesture")),
                    i32::from(!self.close_only),
                );
                params.set_bool(Some(&CefString::from("awaitPromise")), 1);
                params.set_bool(Some(&CefString::from("returnByValue")), 1);
                self.send(browser, Step::Toggle, "Runtime.evaluate", Some(&mut params))
            }
            Step::Toggle => {
                let event = match result["result"]["value"].as_str()? {
                    "opened" => {
                        self.source_tab.set(Some(self.tab_id));
                        "picture_in_picture.opened"
                    }
                    "closed" => "picture_in_picture.closed",
                    _ => "picture_in_picture.unavailable",
                };
                diagnostics::event(event);
                Some(())
            }
        }
    }
}
