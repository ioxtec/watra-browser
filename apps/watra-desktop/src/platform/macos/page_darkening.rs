use crate::{page_darkening::PageDarkening, renderer_host::TerminalPresentation};
use cef::{Browser, CefString, ImplBrowser, ImplBrowserHost, ImplDictionaryValue, ImplFrame};
use std::cell::Cell;

#[derive(Default)]
pub(super) struct PageDarkeningOverride {
    applied: Cell<bool>,
}

impl PageDarkeningOverride {
    pub(super) fn refresh(
        &self,
        browser: &Browser,
        settings: &PageDarkening,
        terminal: TerminalPresentation,
    ) {
        if let Some(frame) = browser.main_frame() {
            let url = CefString::from(&frame.url()).to_string();
            self.apply(browser, &url, settings, terminal, false);
        }
    }

    pub(super) fn apply(
        &self,
        browser: &Browser,
        url: &str,
        settings: &PageDarkening,
        terminal: TerminalPresentation,
        new_document: bool,
    ) {
        let enabled = terminal == TerminalPresentation::Page && settings.applies_to(url);
        if enabled == self.applied.get() && !(enabled && new_document) {
            return;
        }
        let Some(host) = browser.host() else {
            return;
        };
        let Some(mut parameters) = cef::dictionary_value_create() else {
            return;
        };
        if enabled {
            parameters.set_bool(Some(&CefString::from("enabled")), 1);
        }
        // An omitted value clears the override and restores Chromium’s defaults.
        if host.execute_dev_tools_method(
            0,
            Some(&CefString::from("Emulation.setAutoDarkModeOverride")),
            Some(&mut parameters),
        ) != 0
        {
            self.applied.set(enabled);
        }
    }
}
