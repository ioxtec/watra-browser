use super::page_scroll::parse_metrics;
use crate::session_store::ScrollPosition;
use cef::rc::Rc as _;
use cef::{
    Browser, CefString, DevToolsMessageObserver, DictionaryValue, ImplBrowser, ImplBrowserHost,
    ImplDevToolsMessageObserver, ImplDictionaryValue, ImplFrame, WrapDevToolsMessageObserver,
};
use serde_json::Value;
use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

const TIMEOUT: Duration = Duration::from_secs(2);
const WORLD: &str = "watra-tab-activity";
const DOCUMENT_CHECK: &str = r#"(() => {
    if (document.readyState !== 'complete' || typeof navigator.userActivation?.hasBeenActive !== 'boolean') return false;
    return !navigator.userActivation.hasBeenActive &&
        !document.querySelector('input:not([type=hidden]), textarea, select, [contenteditable]:not([contenteditable=false]), iframe, frame, fencedframe, embed, object, canvas, audio, video') &&
        !document.pictureInPictureElement && !document.fullscreenElement;
})()"#;

#[derive(Clone, Copy)]
enum Step {
    ResetMedia,
    EnableMedia,
    EnableMetrics,
    FrameTree,
    CreateWorld,
    Document,
    RuntimeMetrics,
    Scroll,
}

#[derive(Clone, Copy)]
pub(super) enum ActivityResult {
    Pending,
    Protected,
    Idle(ScrollPosition),
}

pub(super) struct ActivityCheck {
    pub(super) tab_id: u64,
    pub(super) url: String,
    pub(super) document_generation: u64,
    expires: Instant,
    state: Rc<CheckState>,
    _registration: cef::Registration,
}

impl ActivityCheck {
    pub(super) fn start(
        browser: &Browser,
        tab_id: u64,
        url: String,
        document_generation: u64,
    ) -> Option<Self> {
        let host = browser.host()?;
        let expires = Instant::now() + TIMEOUT;
        let state = Rc::new(CheckState {
            url: url.clone(),
            expires,
            pending: Cell::new(None),
            result: Cell::new(ActivityResult::Pending),
        });
        let mut observer = ActivityObserver::new(state.clone());
        let registration = host.add_dev_tools_message_observer(Some(&mut observer))?;
        // Other browser features can keep the DevTools session attached between checks.
        // Re-enable media discovery so this check observes existing players.
        state.request(browser, Step::ResetMedia, "Media.disable", None)?;
        Some(Self {
            tab_id,
            url,
            document_generation,
            expires,
            state,
            _registration: registration,
        })
    }

    pub(super) fn result(&self) -> ActivityResult {
        if Instant::now() >= self.expires {
            return ActivityResult::Protected;
        }
        self.state.result.get()
    }
}

struct CheckState {
    url: String,
    expires: Instant,
    pending: Cell<Option<(i32, Step)>>,
    result: Cell<ActivityResult>,
}

impl CheckState {
    fn request(
        &self,
        browser: &Browser,
        step: Step,
        method: &str,
        params: Option<&mut DictionaryValue>,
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

    fn protect(&self) {
        self.pending.take();
        self.result.set(ActivityResult::Protected);
    }

    fn received(&self, browser: &Browser, step: Step, bytes: &[u8]) -> Option<()> {
        let value: Value = serde_json::from_slice(bytes).ok()?;
        match step {
            Step::ResetMedia => self.request(browser, Step::EnableMedia, "Media.enable", None),
            Step::EnableMedia => {
                self.request(browser, Step::EnableMetrics, "Performance.enable", None)
            }
            Step::EnableMetrics => {
                self.request(browser, Step::FrameTree, "Page.getFrameTree", None)
            }
            Step::FrameTree => {
                let tree = &value["frameTree"];
                if tree.get("childFrames").is_some_and(|children| {
                    children.as_array().is_none_or(|frames| !frames.is_empty())
                }) {
                    return None;
                }
                let frame = &tree["frame"];
                if Some(self.url.split('#').next()?) != frame["url"].as_str() {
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
                self.request(
                    browser,
                    Step::CreateWorld,
                    "Page.createIsolatedWorld",
                    Some(&mut params),
                )
            }
            Step::CreateWorld => {
                let context = i32::try_from(value["executionContextId"].as_i64()?).ok()?;
                let mut params = cef::dictionary_value_create()?;
                params.set_int(Some(&CefString::from("contextId")), context);
                params.set_bool(Some(&CefString::from("returnByValue")), 1);
                params.set_string(
                    Some(&CefString::from("expression")),
                    Some(&CefString::from(DOCUMENT_CHECK)),
                );
                self.request(
                    browser,
                    Step::Document,
                    "Runtime.evaluate",
                    Some(&mut params),
                )
            }
            Step::Document if value["result"]["value"].as_bool() == Some(true) => self.request(
                browser,
                Step::RuntimeMetrics,
                "Performance.getMetrics",
                None,
            ),
            Step::RuntimeMetrics if runtime_is_quiet(&value) => {
                self.request(browser, Step::Scroll, "Page.getLayoutMetrics", None)
            }
            Step::Scroll => {
                self.result.set(ActivityResult::Idle(parse_metrics(bytes)?));
                Some(())
            }
            Step::Document | Step::RuntimeMetrics => None,
        }
    }
}

fn runtime_is_quiet(value: &Value) -> bool {
    let Some(metrics) = value["metrics"].as_array() else {
        return false;
    };
    [
        "AudioHandlers",
        "AudioWorkletProcessors",
        "RTCPeerConnections",
    ]
    .into_iter()
    .all(|name| {
        metrics
            .iter()
            .find(|metric| metric["name"].as_str() == Some(name))
            .and_then(|metric| metric["value"].as_f64())
            == Some(0.0)
    })
}

cef::wrap_dev_tools_message_observer! {
    struct ActivityObserver { state: Rc<CheckState> }
    impl DevToolsMessageObserver {
        fn on_dev_tools_method_result(&self, browser: Option<&mut Browser>, id: i32, success: i32, bytes: Option<&[u8]>) {
            let Some((expected, step)) = self.state.pending.get() else { return; };
            if id != expected {
                return;
            }
            self.state.pending.take();
            if Instant::now() < self.state.expires
                && success != 0
                && let Some(browser) = browser
                && browser.main_frame().is_some_and(|frame| CefString::from(&frame.url()).to_string() == self.state.url)
                && let Some(bytes) = bytes.filter(|bytes| bytes.len() <= 65536)
                && self.state.received(browser, step, bytes).is_some()
            {
                return;
            }
            self.state.protect();
        }

        fn on_dev_tools_event(&self, _browser: Option<&mut Browser>, method: Option<&CefString>, _params: Option<&[u8]>) {
            if method.is_some_and(|method| method.to_string().starts_with("Media.")) {
                self.state.protect();
            }
        }

        fn on_dev_tools_agent_detached(&self, _browser: Option<&mut Browser>) {
            self.state.protect();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn incomplete_runtime_metrics_do_not_establish_that_a_tab_is_idle() {
        let fixtures = [
            Value::Null,
            json!({"metrics": []}),
            json!({"metrics": [
                {"name": "AudioHandlers", "value": 0},
                {"name": "AudioWorkletProcessors", "value": 0},
            ]}),
        ];
        assert!(fixtures.iter().all(|metrics| !runtime_is_quiet(metrics)));
    }

    #[test]
    fn live_audio_and_web_rtc_each_protect_the_tab() {
        let metrics = |audio, worklet, rtc| {
            json!({"metrics": [
                {"name": "AudioHandlers", "value": audio},
                {"name": "AudioWorkletProcessors", "value": worklet},
                {"name": "RTCPeerConnections", "value": rtc},
            ]})
        };
        assert!(runtime_is_quiet(&metrics(0, 0, 0)));
        assert!(!runtime_is_quiet(&metrics(1, 0, 0)));
        assert!(!runtime_is_quiet(&metrics(0, 1, 0)));
        assert!(!runtime_is_quiet(&metrics(0, 0, 1)));
    }
}
