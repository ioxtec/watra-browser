use crate::{diagnostics, renderer_host::TerminalPresentation};
use cef::rc::Rc as _;
use cef::{
    Browser, CefString, DevToolsMessageObserver, DictionaryValue, ImplBrowser, ImplBrowserHost,
    ImplDevToolsMessageObserver, ImplDictionaryValue, ImplFrame, WrapDevToolsMessageObserver,
};
use serde_json::Value;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

const SCRIPT: &str = include_str!("terminal_view.js");
const WORLD: &str = "watra-terminal-view";

#[derive(Default)]
pub(super) struct TerminalView {
    mode: Cell<TerminalPresentation>,
    touched: Cell<bool>,
    command: RefCell<Option<cef::Registration>>,
}

impl TerminalView {
    pub(super) fn mode(&self, browser: &Browser) -> Option<TerminalPresentation> {
        web_url(browser).map(|_| self.presentation())
    }

    pub(super) fn presentation(&self) -> TerminalPresentation {
        self.mode.get()
    }

    pub(super) fn set_mode(&self, browser: &Browser, mode: TerminalPresentation, label: &str) {
        let Some(url) = web_url(browser) else {
            return;
        };
        if self.mode.get() != mode {
            self.touched.set(true);
            self.mode.set(mode);
            self.render(browser, url, label);
        }
    }

    pub(super) fn document_loaded(&self, browser: &Browser, label: &str) {
        if self.touched.get()
            && let Some(url) = web_url(browser)
        {
            self.render(browser, url, label);
        }
    }

    fn render(&self, browser: &Browser, url: String, label: &str) {
        self.command.take();
        self.command
            .replace(start(browser, self.mode.get(), url, label));
    }
}

fn web_url(browser: &Browser) -> Option<String> {
    let url = CefString::from(&browser.main_frame()?.url()).to_string();
    url::Url::parse(&url)
        .is_ok_and(|url| matches!(url.scheme(), "http" | "https"))
        .then_some(url)
}

#[derive(Clone, Copy)]
enum Step {
    FrameTree,
    World,
    Render,
}

struct Command {
    url: String,
    mode: TerminalPresentation,
    label: String,
    pending: Cell<Option<(i32, Step)>>,
}

fn start(
    browser: &Browser,
    mode: TerminalPresentation,
    url: String,
    label: &str,
) -> Option<cef::Registration> {
    let host = browser.host()?;
    let command = Rc::new(Command {
        url,
        mode,
        label: label.to_owned(),
        pending: Cell::new(None),
    });
    let mut observer = ViewObserver::new(command.clone());
    let registration = host.add_dev_tools_message_observer(Some(&mut observer))?;
    command.send(browser, Step::FrameTree, "Page.getFrameTree", None)?;
    Some(registration)
}

impl Command {
    fn send(
        &self,
        browser: &Browser,
        step: Step,
        method: &str,
        params: Option<&mut DictionaryValue>,
    ) -> Option<()> {
        // CEF allocates the ID so independent consumers can share the browser.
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
                if frame["url"].as_str()?.split('#').next() != self.url.split('#').next() {
                    return None;
                }
                let mut params = cef::dictionary_value_create()?;
                params.set_string(
                    Some(&CefString::from("frameId")),
                    Some(&CefString::from(frame["id"].as_str()?)),
                );
                params.set_string(
                    Some(&CefString::from("worldName")),
                    Some(&CefString::from(WORLD)),
                );
                self.send(
                    browser,
                    Step::World,
                    "Page.createIsolatedWorld",
                    Some(&mut params),
                )
            }
            Step::World => {
                let context = i32::try_from(result["executionContextId"].as_i64()?).ok()?;
                let mode = match self.mode {
                    TerminalPresentation::Page => None,
                    TerminalPresentation::Ascii => Some("ascii"),
                    TerminalPresentation::Text => Some("text"),
                };
                let arguments = serde_json::json!([self.url, mode, self.label]);
                let expression = format!("({SCRIPT})(...{arguments})");
                let mut params = cef::dictionary_value_create()?;
                params.set_int(Some(&CefString::from("contextId")), context);
                params.set_bool(Some(&CefString::from("returnByValue")), 1);
                params.set_string(
                    Some(&CefString::from("expression")),
                    Some(&CefString::from(expression.as_str())),
                );
                self.send(browser, Step::Render, "Runtime.evaluate", Some(&mut params))
            }
            Step::Render => {
                let signal = match result["result"]["value"].as_str()? {
                    "ascii" => "terminal_view.ascii",
                    "text" => "terminal_view.text",
                    "off" => "terminal_view.off",
                    _ => return None,
                };
                diagnostics::event(signal);
                Some(())
            }
        }
    }
}

cef::wrap_dev_tools_message_observer! {
    struct ViewObserver { command: Rc<Command> }
    impl DevToolsMessageObserver {
        fn on_dev_tools_method_result(&self, browser: Option<&mut Browser>, id: i32, success: i32, result: Option<&[u8]>) {
            let Some((expected, step)) = self.command.pending.get() else { return; };
            if id != expected {
                return;
            }
            self.command.pending.take();
            if success != 0
                && let Some(browser) = browser
                && web_url(browser).as_deref() == Some(self.command.url.as_str())
                && let Some(result) = result.filter(|bytes| bytes.len() < 1024 * 1024)
                && let Ok(result) = serde_json::from_slice::<Value>(result)
            {
                self.command.advance(browser, step, &result);
            }
        }

        fn on_dev_tools_agent_detached(&self, _browser: Option<&mut Browser>) {
            self.command.pending.take();
        }
    }
}
