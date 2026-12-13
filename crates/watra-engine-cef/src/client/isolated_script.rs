use cef::{
    Browser, CefString, DevToolsMessageObserver, ImplBrowser, ImplBrowserHost, ImplDictionaryValue,
    Registration,
};

/// Expose a narrow event binding to a named isolated world on current and future documents.
pub fn install_isolated_document_binding(
    browser: &Browser,
    observer: &mut DevToolsMessageObserver,
    world: &str,
    name: &str,
    source: &str,
) -> Option<Registration> {
    let host = browser.host()?;
    let registration = host.add_dev_tools_message_observer(Some(observer))?;
    let mut binding = cef::dictionary_value_create()?;
    binding.set_string(Some(&CefString::from("name")), Some(&CefString::from(name)));
    binding.set_string(
        Some(&CefString::from("executionContextName")),
        Some(&CefString::from(world)),
    );
    let mut script = cef::dictionary_value_create()?;
    script.set_string(
        Some(&CefString::from("worldName")),
        Some(&CefString::from(world)),
    );
    script.set_string(
        Some(&CefString::from("source")),
        Some(&CefString::from(source)),
    );
    script.set_bool(Some(&CefString::from("runImmediately")), 1);
    // Alloy requires the Page domain to be enabled for subsequent documents.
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
