use cef::rc::Rc as _;
use cef::{
    Browser, CefString, DevToolsMessageObserver, ImplBrowser, ImplBrowserHost,
    ImplDevToolsMessageObserver, ImplDictionaryValue, Registration, WrapDevToolsMessageObserver,
};
use serde_json::Value;
use std::{cell::RefCell, collections::HashSet, rc::Rc};
use watra_engine_api::PageEvent;

const WORLD: &str = "watra-link-preview";
const BINDING: &str = "watraRequestLinkPreview";

/// The renderer's page world never receives Watra's preview action binding.
pub fn install_peek_gesture(
    browser: &Browser,
    page_event: Rc<dyn Fn(PageEvent)>,
) -> Option<Registration> {
    let host = browser.host()?;
    let mut observer = PeekBindings::new(Rc::default(), page_event);
    let registration = host.add_dev_tools_message_observer(Some(&mut observer))?;
    let mut binding = cef::dictionary_value_create()?;
    binding.set_string(
        Some(&CefString::from("name")),
        Some(&CefString::from(BINDING)),
    );
    binding.set_string(
        Some(&CefString::from("executionContextName")),
        Some(&CefString::from(WORLD)),
    );
    let mut script = cef::dictionary_value_create()?;
    script.set_string(
        Some(&CefString::from("worldName")),
        Some(&CefString::from(WORLD)),
    );
    script.set_string(
        Some(&CefString::from("source")),
        Some(&CefString::from(include_str!("peek_click.js"))),
    );
    script.set_bool(Some(&CefString::from("runImmediately")), 1);
    // With Alloy, Page must be enabled for the script to run on subsequent documents.
    for (method, params) in [
        ("Page.enable", None),
        ("Runtime.enable", None),
        ("Runtime.addBinding", Some(&mut binding)),
        ("Page.addScriptToEvaluateOnNewDocument", Some(&mut script)),
    ] {
        if host.execute_dev_tools_method(0, Some(&CefString::from(method)), params) == 0 {
            return None;
        }
    }
    Some(registration)
}

cef::wrap_dev_tools_message_observer! {
    struct PeekBindings {
        contexts: Rc<RefCell<HashSet<i64>>>,
        page_event: Rc<dyn Fn(PageEvent)>,
    }
    impl DevToolsMessageObserver {
        fn on_dev_tools_event(
            &self,
            _browser: Option<&mut Browser>,
            method: Option<&CefString>,
            params: Option<&[u8]>,
        ) {
            let Some(method) = method.map(ToString::to_string) else { return; };
            if method == "Runtime.executionContextsCleared" {
                self.contexts.borrow_mut().clear();
                return;
            }
            if !matches!(method.as_str(), "Runtime.executionContextCreated" | "Runtime.executionContextDestroyed" | "Runtime.bindingCalled") {
                return;
            }
            let Some(params) = params.filter(|params| params.len() <= 65536) else { return; };
            let Ok(params) = serde_json::from_slice::<Value>(params) else { return; };
            match method.as_str() {
                "Runtime.executionContextCreated" => {
                    let context = &params["context"];
                    if context["name"].as_str() == Some(WORLD)
                        && context["auxData"]["isDefault"].as_bool() == Some(false)
                        && let Some(id) = context["id"].as_i64()
                    {
                        self.contexts.borrow_mut().insert(id);
                    }
                }
                "Runtime.executionContextDestroyed" => {
                    if let Some(id) = params["executionContextId"].as_i64() {
                        self.contexts.borrow_mut().remove(&id);
                    }
                }
                "Runtime.bindingCalled" => {
                    if let Some(url) = bound_web_link(&self.contexts.borrow(), &params) {
                        (self.page_event)(PageEvent::PeekAtLink { url });
                    }
                }
                _ => {}
            }
        }

        fn on_dev_tools_agent_detached(&self, _browser: Option<&mut Browser>) {
            self.contexts.borrow_mut().clear();
        }
    }
}

fn bound_web_link(contexts: &HashSet<i64>, params: &Value) -> Option<String> {
    let context = params["executionContextId"].as_i64()?;
    if !contexts.contains(&context) || params["name"].as_str()? != BINDING {
        return None;
    }
    let url = params["payload"].as_str()?;
    url::Url::parse(url)
        .is_ok_and(|parsed| matches!(parsed.scheme(), "http" | "https"))
        .then(|| url.to_owned())
}

#[cfg(test)]
mod tests {
    use super::{BINDING, bound_web_link};
    use serde_json::json;
    use std::collections::HashSet;

    #[test]
    fn accepts_only_a_web_link_from_a_registered_isolated_context() {
        let contexts = HashSet::from([5]);
        let call = |context, name, url| {
            json!({
                "executionContextId": context,
                "name": name,
                "payload": url,
            })
        };
        let web = "https://example.test/preview";
        assert_eq!(
            bound_web_link(&contexts, &call(5, BINDING, web)),
            Some(web.into())
        );
        assert!(bound_web_link(&contexts, &call(6, BINDING, web)).is_none());
        assert!(bound_web_link(&contexts, &call(5, "other", web)).is_none());
        assert!(bound_web_link(&contexts, &call(5, BINDING, "file:///tmp/test")).is_none());
    }
}
