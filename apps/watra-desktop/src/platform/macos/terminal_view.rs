use crate::{diagnostics, renderer_host::TerminalPresentation};
use cef::rc::Rc as _;
use cef::{
    Browser, CefString, DevToolsMessageObserver, DictionaryValue, ImplBrowser, ImplBrowserHost,
    ImplDevToolsMessageObserver, ImplDictionaryValue, ImplFrame, WrapDevToolsMessageObserver,
};
use serde_json::Value;
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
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
    EnablePage,
    Resource,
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
    frame_id: RefCell<String>,
    queued_images: RefCell<VecDeque<String>>,
    current_image: RefCell<Option<String>>,
    page_enabled: Cell<bool>,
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
        frame_id: RefCell::default(),
        queued_images: RefCell::default(),
        current_image: RefCell::default(),
        page_enabled: Cell::new(false),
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
        self.next_sample.set(now + Duration::from_millis(120));
        self.evaluate(
            browser,
            Step::Collect,
            "globalThis.watraTerminalView?.pendingImages?.()",
            false,
        );
    }

    fn matches_url(&self, browser: &Browser, step: Step) -> bool {
        web_url(browser).is_some_and(|url| match step {
            Step::Collect | Step::EnablePage | Step::Resource | Step::Apply => {
                url::Url::parse(&url)
                    .ok()
                    .zip(url::Url::parse(&self.url).ok())
                    .is_some_and(|(current, original)| current.origin() == original.origin())
            }
            _ => url == self.url,
        })
    }

    fn next_image(&self, browser: &Browser) -> Option<()> {
        let url = self.queued_images.borrow_mut().pop_front()?;
        self.current_image.replace(Some(url.clone()));
        if self.page_enabled.get() {
            let mut params = cef::dictionary_value_create()?;
            params.set_string(
                Some(&CefString::from("frameId")),
                Some(&CefString::from(self.frame_id.borrow().as_str())),
            );
            params.set_string(
                Some(&CefString::from("url")),
                Some(&CefString::from(url.as_str())),
            );
            self.send(
                browser,
                Step::Resource,
                "Page.getResourceContent",
                Some(&mut params),
            )
        } else {
            self.apply_image(browser, None)
        }
    }

    fn apply_image(&self, browser: &Browser, bytes: Option<&str>) -> Option<()> {
        let url = self.current_image.take()?;
        let args = serde_json::json!([url, bytes]);
        let expression = format!("globalThis.watraTerminalView?.acceptImage?.(...{args})");
        self.evaluate(browser, Step::Apply, &expression, true)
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
                let frame_id = frame["id"].as_str()?;
                self.frame_id.replace(frame_id.to_owned());
                let mut params = cef::dictionary_value_create()?;
                params.set_string(
                    Some(&CefString::from("frameId")),
                    Some(&CefString::from(frame_id)),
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
                let queue: VecDeque<_> = result["result"]["value"]
                    .as_array()?
                    .iter()
                    .take(8)
                    .filter_map(Value::as_str)
                    .filter(|url| {
                        url.len() <= 4096
                            && url::Url::parse(url).is_ok_and(|url| {
                                matches!(url.scheme(), "http" | "https")
                                    && url.username().is_empty()
                                    && url.password().is_none()
                            })
                    })
                    .map(str::to_owned)
                    .collect();
                if queue.is_empty() {
                    return Some(());
                }
                self.queued_images.replace(queue);
                if self.page_enabled.get() {
                    self.next_image(browser)
                } else {
                    self.send(browser, Step::EnablePage, "Page.enable", None)
                }
            }
            Step::EnablePage => {
                self.page_enabled.set(true);
                self.next_image(browser)
            }
            Step::Resource => {
                let bytes = (result["base64Encoded"].as_bool() == Some(true))
                    .then(|| result["content"].as_str())
                    .flatten();
                self.apply_image(browser, bytes)
            }
            Step::Apply => self.next_image(browser),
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
            let Some(browser) = browser.filter(|browser| self.command.matches_url(browser, step)) else {
                return;
            };
            let limit = if matches!(step, Step::Resource) { 4 } else { 1 };
            if let Some(result) = result.filter(|bytes| success != 0 && bytes.len() < limit * 1024 * 1024)
                .and_then(|bytes| serde_json::from_slice::<Value>(bytes).ok())
            {
                self.command.advance(browser, step, &result);
            } else {
                match step {
                    Step::EnablePage | Step::Apply => { self.command.next_image(browser); }
                    Step::Resource => { self.command.apply_image(browser, None); }
                    _ => {}
                }
            }
        }

        fn on_dev_tools_agent_detached(&self, _browser: Option<&mut Browser>) {
            self.command.pending.take();
            self.command.context.take();
        }
    }
}
