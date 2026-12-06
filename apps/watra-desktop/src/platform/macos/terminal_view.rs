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
    time::{Duration, Instant},
};

const SCRIPT: &str = include_str!("terminal_view.js");
const PAGE_SCRIPT: &str = include_str!("terminal_page_view.js");
const WORLD: &str = "watra-terminal-view";

#[derive(Default)]
pub(super) struct TerminalView {
    mode: Cell<TerminalPresentation>,
    touched: Cell<bool>,
    command: RefCell<Option<ActiveCommand>>,
}

impl TerminalView {
    pub(super) fn mode(&self, browser: &Browser) -> Option<TerminalPresentation> {
        web_url(browser).map(|_| self.mode.get())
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

    pub(super) fn sample(&self, browser: &Browser) {
        if self.mode.get() != TerminalPresentation::Ascii {
            return;
        }
        let command = self
            .command
            .borrow()
            .as_ref()
            .map(|active| active.command.clone());
        if let Some(command) = command {
            command.sample(browser);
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
    Collect,
    Capture,
    Apply,
}

struct ActiveCommand {
    _registration: cef::Registration,
    command: Rc<Command>,
}

struct Command {
    url: String,
    mode: TerminalPresentation,
    label: String,
    pending: Cell<Option<(i32, Step)>>,
    context: Cell<Option<i32>>,
    capture_token: Cell<Option<u32>>,
    next_sample: Cell<Instant>,
}

fn start(
    browser: &Browser,
    mode: TerminalPresentation,
    url: String,
    label: &str,
) -> Option<ActiveCommand> {
    let host = browser.host()?;
    let command = Rc::new(Command {
        url,
        mode,
        label: label.to_owned(),
        pending: Cell::new(None),
        context: Cell::new(None),
        capture_token: Cell::new(None),
        next_sample: Cell::new(Instant::now()),
    });
    let mut observer = ViewObserver::new(command.clone());
    let registration = host.add_dev_tools_message_observer(Some(&mut observer))?;
    command.send(browser, Step::FrameTree, "Page.getFrameTree", None)?;
    Some(ActiveCommand {
        _registration: registration,
        command,
    })
}

impl Command {
    fn sample(&self, browser: &Browser) {
        let now = Instant::now();
        if self.context.get().is_none()
            || self.pending.get().is_some()
            || now < self.next_sample.get()
            || !self.matches_url(browser, Step::Collect)
        {
            return;
        }
        self.next_sample.set(now + Duration::from_millis(330));
        self.evaluate(
            browser,
            Step::Collect,
            "globalThis.watraTerminalView?.captureRequest?.()",
            false,
        );
    }

    fn matches_url(&self, browser: &Browser, step: Step) -> bool {
        web_url(browser).is_some_and(|url| match step {
            Step::Collect | Step::Capture | Step::Apply => {
                url.split('#').next() == self.url.split('#').next()
            }
            _ => url == self.url,
        })
    }

    fn evaluate(
        &self,
        browser: &Browser,
        step: Step,
        expression: &str,
        await_promise: bool,
    ) -> Option<()> {
        let mut params = cef::dictionary_value_create()?;
        params.set_int(Some(&CefString::from("contextId")), self.context.get()?);
        params.set_bool(Some(&CefString::from("returnByValue")), 1);
        params.set_bool(
            Some(&CefString::from("awaitPromise")),
            i32::from(await_promise),
        );
        params.set_string(
            Some(&CefString::from("expression")),
            Some(&CefString::from(expression)),
        );
        self.send(browser, step, "Runtime.evaluate", Some(&mut params))
    }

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
                let expression = format!("({SCRIPT})(...{arguments}, ({PAGE_SCRIPT}))");
                self.context.set(Some(context));
                self.evaluate(browser, Step::Render, &expression, false)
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
            Step::Collect => {
                let token = u32::try_from(result["result"]["value"].as_u64()?).ok()?;
                self.capture_token.set(Some(token));
                let mut params = cef::dictionary_value_create()?;
                params.set_string(
                    Some(&CefString::from("format")),
                    Some(&CefString::from("jpeg")),
                );
                params.set_int(Some(&CefString::from("quality")), 60);
                params.set_bool(Some(&CefString::from("captureBeyondViewport")), 0);
                self.send(
                    browser,
                    Step::Capture,
                    "Page.captureScreenshot",
                    Some(&mut params),
                )
            }
            Step::Capture => {
                let token = self.capture_token.take()?;
                let data = result["data"].as_str()?;
                // Only the isolated terminal renderer sees the transient viewport bitmap.
                let data = serde_json::to_string(data).ok()?;
                let expression =
                    format!("globalThis.watraTerminalView?.acceptCapture?.({token}, {data})");
                self.evaluate(browser, Step::Apply, &expression, true)
            }
            Step::Apply => Some(()),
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
                && self.command.matches_url(browser, step)
                && let Some(result) = result.filter(|bytes| {
                    let limit = if matches!(step, Step::Capture) { 4 } else { 1 };
                    bytes.len() < limit * 1024 * 1024
                })
                && let Ok(result) = serde_json::from_slice::<Value>(result)
            {
                self.command.advance(browser, step, &result);
            }
        }

        fn on_dev_tools_agent_detached(&self, _browser: Option<&mut Browser>) {
            self.command.pending.take();
            self.command.context.take();
        }
    }
}
