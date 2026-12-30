use super::window_chrome::native_window;
use crate::{
    browser_shell::{BrowserShell, SpaceNavigationTarget},
    session_store::is_private_space,
};
use block2::RcBlock;
use gpui::{Application, Window};
use objc2::MainThreadMarker;
use objc2_app_kit::{NSAlert, NSAlertFirstButtonReturn, NSPopUpButton};
use objc2_foundation::{NSSize, NSString};
use std::{cell::RefCell, collections::VecDeque, rc::Rc};
use url::Url;

fn web_link(raw: &str) -> Option<Url> {
    if raw.chars().any(char::is_control) {
        return None;
    }
    let url = Url::parse(raw).ok()?;
    (matches!(url.scheme(), "http" | "https")
        && url.has_host()
        && url.username().is_empty()
        && url.password().is_none())
    .then_some(url)
}

#[derive(Default)]
pub(super) struct ExternalLinks {
    incoming: Rc<RefCell<VecDeque<Url>>>,
    selected: Rc<RefCell<Option<(String, Url)>>>,
}

impl ExternalLinks {
    pub(super) fn register(&self, app: &Application) {
        // Launch Services can deliver links before the first window exists.
        let incoming = self.incoming.clone();
        app.on_open_urls(move |urls| {
            incoming
                .borrow_mut()
                .extend(urls.iter().filter_map(|raw| web_link(raw)));
        });
        self.incoming.borrow_mut().extend(
            std::env::args_os()
                .skip_while(|arg| arg != "--")
                .skip(1)
                .filter_map(|arg| web_link(arg.to_str()?)),
        );
    }

    pub(super) fn poll(&mut self, shell: &mut BrowserShell, window: &Window) -> bool {
        if shell.switching_space() {
            return false;
        }
        if let Some((id, url)) = self.selected.borrow_mut().take() {
            return shell.navigate_in_space(
                &id,
                url.as_str(),
                SpaceNavigationTarget::NewTab,
                window,
            );
        }
        if self.incoming.borrow().is_empty() {
            return false;
        }
        let Some(parent) = native_window(window) else {
            return false;
        };
        if parent.attachedSheet().is_some() {
            return false;
        }
        let Some(url) = self.incoming.borrow_mut().pop_front() else {
            return false;
        };
        window.activate_window();
        let spaces = shell.spaces();
        if let [(id, _, _, _)] = spaces.as_slice() {
            let id = id.to_string();
            return shell.navigate_in_space(
                &id,
                url.as_str(),
                SpaceNavigationTarget::NewTab,
                window,
            );
        }
        let mtm = MainThreadMarker::new().expect("Space picker requires the main thread");
        let alert = NSAlert::new(mtm);
        let text = |key| NSString::from_str(&shell.localization.text(key));
        alert.setMessageText(&text("external-link-space"));
        alert.setInformativeText(&NSString::from_str(&url.origin().ascii_serialization()));
        alert.addButtonWithTitle(&text("address-open"));
        alert
            .addButtonWithTitle(&text("space-cancel"))
            .setKeyEquivalent(&NSString::from_str("\u{1b}"));
        let picker = NSPopUpButton::new(mtm);
        picker.setFrameSize(NSSize::new(300., 26.));
        let mut ids = Vec::new();
        for (index, (id, name, _, active)) in spaces.into_iter().enumerate() {
            let label = if is_private_space(id) {
                format!("{name} ({})", shell.localization.text("private-badge"))
            } else {
                name.to_owned()
            };
            // AppKit removes duplicate menu titles. Space names need not be unique.
            picker.addItemWithTitle(&NSString::from_str(&format!("{}. {label}", index + 1)));
            if active {
                picker.selectItemAtIndex(index as isize);
            }
            ids.push(id.to_owned());
        }
        alert.setAccessoryView(Some(&picker));
        let selected = self.selected.clone();
        let completion = RcBlock::new(move |response| {
            if response == NSAlertFirstButtonReturn
                && let Some(id) = ids.get(picker.indexOfSelectedItem() as usize)
            {
                *selected.borrow_mut() = Some((id.clone(), url.clone()));
            }
        });
        alert.beginSheetModalForWindow_completionHandler(&parent, Some(&completion));
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn external_links_preserve_path_query_and_fragment() {
        let link = "https://example.org/a%20b?q=one%26two#section";
        assert_eq!(web_link(link).unwrap().as_str(), link);
        assert!(web_link("http://[::1]:8080/").is_some());
    }

    #[test]
    fn rejects_non_web_targets_credentials_and_search_terms() {
        for raw in [
            "file:///tmp/test",
            "javascript:void(0)",
            "data:text/html,test",
            "watra://settings",
            "https://name@example.org",
            "https://example.org/\n",
            "some words",
            "example.org",
        ] {
            assert!(web_link(raw).is_none());
        }
    }
}
