use crate::diagnostics;
use cef::rc::Rc as _;
use cef::{
    Browser, CefString, DevToolsMessageObserver, ImplBrowser, ImplBrowserHost,
    ImplDevToolsMessageObserver, ImplDictionaryValue, ImplFrame, Registration,
    WrapDevToolsMessageObserver,
};
use serde_json::Value;
use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

#[derive(Clone, Copy)]
enum Step {
    FrameTree,
    IsolatedWorld,
    Observe(i32),
    Bind(i32),
    Check(i32),
    Toggle,
}

const WORLD: &str = "watra-picture-in-picture";
const CLOSED_BINDING: &str = "watraPictureInPictureClosed";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    Toggle,
    Close,
    Automatic,
}

impl Mode {
    fn argument(self) -> &'static str {
        match self {
            Self::Toggle => "toggle",
            Self::Close => "close",
            Self::Automatic => "automatic",
        }
    }
}

#[derive(Default)]
pub(super) struct Activity {
    pub(super) recent_source: Cell<Option<u64>>,
    pub(super) automatic_enabled: Cell<bool>,
    active: Cell<Option<u64>>,
    automatic_started: Cell<Option<Instant>>,
}

impl Activity {
    pub(super) fn can_start_automatically(&self) -> bool {
        self.automatic_enabled.get()
            && self.active.get().is_none()
            && self
                .automatic_started
                .get()
                .is_none_or(|start| start.elapsed() >= Duration::from_secs(2))
    }

    pub(super) fn closed(&self, tab_id: u64) {
        if self.active.get() == Some(tab_id) {
            self.active.set(None);
        }
    }
}

pub(super) fn run(
    browser: &Browser,
    tab_id: u64,
    activity: Rc<Activity>,
    mode: Mode,
) -> Option<Registration> {
    let host = browser.host()?;
    let frame = browser.main_frame()?;
    let url = CefString::from(&frame.url()).to_string();
    if !url::Url::parse(&url).is_ok_and(|url| matches!(url.scheme(), "http" | "https")) {
        return None;
    }
    let pending = Rc::new(Cell::new(None));
    let mut observer = PictureInPicture::new(
        url,
        pending.clone(),
        tab_id,
        activity.clone(),
        mode,
        Cell::new(None),
    );
    let registration = host.add_dev_tools_message_observer(Some(&mut observer))?;
    let id = host.execute_dev_tools_method(0, Some(&CefString::from("Page.getFrameTree")), None);
    if id == 0 {
        return None;
    }
    pending.set(Some((id, Step::FrameTree)));
    if mode == Mode::Automatic {
        activity.automatic_started.set(Some(Instant::now()));
    }
    Some(registration)
}

cef::wrap_dev_tools_message_observer! {
    struct PictureInPicture {
        url: String,
        pending: Rc<Cell<Option<(i32, Step)>>>,
        tab_id: u64,
        activity: Rc<Activity>,
        mode: Mode,
        observed_context: Cell<Option<i32>>,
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

        fn on_dev_tools_event(
            &self,
            _browser: Option<&mut Browser>,
            method: Option<&CefString>,
            params: Option<&[u8]>,
        ) {
            let Some(context) = self.observed_context.get() else { return; };
            let Some(method) = method.map(ToString::to_string) else { return; };
            if method == "Runtime.executionContextsCleared" {
                self.activity.closed(self.tab_id);
                self.observed_context.set(None);
            } else if method == "Runtime.bindingCalled"
                && let Some(params) = params.filter(|params| params.len() <= 8192)
                && let Ok(event) = serde_json::from_slice::<Value>(params)
                && event["executionContextId"].as_i64() == Some(i64::from(context))
                && event["name"].as_str() == Some(CLOSED_BINDING)
                && event["payload"].as_str() == Some("closed")
            {
                self.activity.closed(self.tab_id);
                diagnostics::event("picture_in_picture.player_closed");
            }
        }

        fn on_dev_tools_agent_detached(&self, _browser: Option<&mut Browser>) {
            self.pending.set(None);
            if self.observed_context.replace(None).is_some() {
                self.activity.closed(self.tab_id);
            }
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
                    Some(&CefString::from(WORLD)),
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
                if self.mode == Mode::Close {
                    return self.evaluate(browser, context);
                }
                self.send(browser, Step::Observe(context), "Runtime.enable", None)
            }
            Step::Observe(context) => {
                let mut params = cef::dictionary_value_create()?;
                params.set_string(
                    Some(&CefString::from("name")),
                    Some(&CefString::from(CLOSED_BINDING)),
                );
                params.set_string(
                    Some(&CefString::from("executionContextName")),
                    Some(&CefString::from(WORLD)),
                );
                self.send(
                    browser,
                    Step::Bind(context),
                    "Runtime.addBinding",
                    Some(&mut params),
                )
            }
            Step::Bind(context) => {
                self.observed_context.set(Some(context));
                if self.mode == Mode::Automatic {
                    self.evaluate_script(
                        browser,
                        context,
                        Step::Check(context),
                        "check-automatic",
                        false,
                    )
                } else {
                    self.evaluate(browser, context)
                }
            }
            Step::Check(context) => {
                if result["result"]["value"].as_str() == Some("ready") {
                    self.evaluate(browser, context)
                } else {
                    self.activity.automatic_started.set(None);
                    None
                }
            }
            Step::Toggle => {
                let event = match result["result"]["value"].as_str()? {
                    "opened" => {
                        self.activity.recent_source.set(Some(self.tab_id));
                        self.activity.active.set(Some(self.tab_id));
                        "picture_in_picture.opened"
                    }
                    "closed" => {
                        self.activity.closed(self.tab_id);
                        "picture_in_picture.closed"
                    }
                    _ => "picture_in_picture.unavailable",
                };
                if self.mode == Mode::Automatic {
                    self.activity.automatic_started.set(None);
                }
                diagnostics::event(event);
                Some(())
            }
        }
    }

    fn evaluate(&self, browser: &Browser, context: i32) -> Option<()> {
        if self.mode == Mode::Automatic
            && (!self.activity.automatic_enabled.get() || self.activity.active.get().is_some())
        {
            self.activity.automatic_started.set(None);
            return None;
        }
        self.evaluate_script(
            browser,
            context,
            Step::Toggle,
            self.mode.argument(),
            self.mode != Mode::Close,
        )
    }

    fn evaluate_script(
        &self,
        browser: &Browser,
        context: i32,
        next: Step,
        mode: &str,
        activate: bool,
    ) -> Option<()> {
        let mut params = cef::dictionary_value_create()?;
        params.set_int(Some(&CefString::from("contextId")), context);
        let expression = format!(
            "({})('{mode}')",
            include_str!("toggle_picture_in_picture.js")
        );
        params.set_string(
            Some(&CefString::from("expression")),
            Some(&CefString::from(expression.as_str())),
        );
        params.set_bool(Some(&CefString::from("userGesture")), i32::from(activate));
        params.set_bool(Some(&CefString::from("awaitPromise")), 1);
        params.set_bool(Some(&CefString::from("returnByValue")), 1);
        self.send(browser, next, "Runtime.evaluate", Some(&mut params))
    }
}
