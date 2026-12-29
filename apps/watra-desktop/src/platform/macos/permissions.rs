mod saved;
use super::window_chrome::native_window;
use crate::localization::Localization;
use block2::RcBlock;
use cef::rc::Rc as _;
use cef::{
    Browser, CefString, Frame, ImplBrowser, ImplFrame, ImplMediaAccessCallback,
    ImplPermissionHandler, ImplPermissionPromptCallback, MediaAccessCallback,
    MediaAccessPermissionTypes as Media, PermissionHandler, PermissionPromptCallback,
    PermissionRequestResult as ResultCode, PermissionRequestTypes as Web, WrapPermissionHandler,
};
use gpui::Window;
use objc2::{MainThreadMarker, rc::Retained};
use objc2_app_kit::{NSAlert, NSAlertSecondButtonReturn, NSAlertThirdButtonReturn, NSWindow};
use objc2_foundation::NSString;
pub(super) use saved::{list, reset};
use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
};
use url::Url;

fn origin(url: &str) -> Option<String> {
    let url = Url::parse(url).ok()?;
    let local = match url.host()? {
        url::Host::Ipv4(ip) => ip.is_loopback(),
        url::Host::Ipv6(ip) => ip.is_loopback(),
        url::Host::Domain(host) => host == "localhost",
    };
    (url.scheme() == "https" || (url.scheme() == "http" && local))
        .then(|| url.origin().ascii_serialization())
}

fn media_label(mask: u32) -> Option<&'static str> {
    let audio = Media::DEVICE_AUDIO_CAPTURE.get_raw();
    let video = Media::DEVICE_VIDEO_CAPTURE.get_raw();
    match mask {
        m if m == audio => Some("permission-mic"),
        m if m == video => Some("permission-camera"),
        m if m == audio | video => Some("permission-both"),
        _ => None,
    }
}

struct Document {
    browser: i32,
    generation: u64,
    origin: String,
}

impl Document {
    fn matches(&self, browser: i32, generation: u64, url: &str) -> bool {
        self.browser == browser
            && self.generation == generation
            && origin(url).as_ref() == Some(&self.origin)
    }
}

// Chromium can report the top-level origin for delegated geolocation requests.
// CEF gives us no requesting frame, so decline when attribution is ambiguous.
fn same_site_frames(browser: &Browser, site: &str) -> bool {
    let count = browser.frame_count();
    if count <= 1 {
        return count == 1;
    }
    let mut ids = cef::CefStringList::default();
    browser.frame_identifiers(Some(&mut ids));
    let mut frames = ids.into_iter();
    frames.len() == count
        && frames.all(|id| {
            browser
                .frame_by_identifier(Some(&CefString::from(id.as_str())))
                .and_then(|frame| origin(&CefString::from(&frame.url()).to_string()))
                .as_deref()
                == Some(site)
        })
}

fn web_label(mask: u32) -> Option<&'static str> {
    if mask == Web::GEOLOCATION.get_raw() {
        Some("permission-location")
    } else if mask == Web::NOTIFICATIONS.get_raw() {
        Some("permission-notifications")
    } else {
        None
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Answer {
    Allow,
    Deny,
    Dismiss,
}

enum Response {
    Media {
        mask: u32,
        callback: MediaAccessCallback,
    },
    Web {
        id: u64,
        callback: PermissionPromptCallback,
    },
}

impl Response {
    fn finish(self, answer: Answer) {
        match self {
            Self::Media { mask, callback } => {
                if answer == Answer::Allow {
                    callback.cont(mask)
                } else {
                    callback.cancel()
                }
            }
            Self::Web { callback, .. } => callback.cont(match answer {
                Answer::Allow => ResultCode::ACCEPT,
                Answer::Deny => ResultCode::DENY,
                Answer::Dismiss => ResultCode::DISMISS,
            }),
        }
    }
}

struct Sheet {
    window: Retained<NSWindow>,
    answer: Rc<Cell<Option<Answer>>>,
}

impl Drop for Sheet {
    fn drop(&mut self) {
        if let Some(parent) = self.window.sheetParent() {
            parent.endSheet(&self.window);
        }
    }
}

struct Request {
    document: Document,
    label: &'static str,
    response: Response,
    sheet: Option<Sheet>,
}

impl Request {
    fn media(
        browser: Option<&mut Browser>,
        frame: Option<&mut Frame>,
        requesting_origin: Option<&CefString>,
        mask: u32,
        generation: u64,
        callback: &MediaAccessCallback,
    ) -> Option<Self> {
        let browser = browser?;
        let frame = frame?;
        if browser.is_popup() != 0 || frame.is_main() == 0 {
            return None;
        }
        let requester = origin(&requesting_origin?.to_string())?;
        if origin(&CefString::from(&frame.url()).to_string())? != requester {
            return None;
        }
        Some(Self {
            document: Document {
                browser: browser.identifier(),
                generation,
                origin: requester,
            },
            label: media_label(mask)?,
            response: Response::Media {
                mask,
                callback: callback.clone(),
            },
            sheet: None,
        })
    }

    fn poll(
        &mut self,
        parent: &NSWindow,
        name: &str,
        private: bool,
        l: &Localization,
    ) -> Option<Answer> {
        if let Some(sheet) = &self.sheet {
            return sheet.answer.get().map(|answer| {
                if parent.isKeyWindow() {
                    answer
                } else {
                    Answer::Dismiss
                }
            });
        }
        if !parent.isKeyWindow() || parent.attachedSheet().is_some() {
            return Some(Answer::Dismiss);
        }
        let alert = NSAlert::new(MainThreadMarker::new().expect("AppKit UI thread"));
        alert.setMessageText(&NSString::from_str(&l.text(self.label)));
        let saved = matches!(self.response, Response::Web { .. });
        let mut detail = format!(
            "{}\n{}: {}\n\n{}",
            self.document.origin,
            l.text("permission-space"),
            name,
            l.text(if self.label == "permission-notifications" {
                "permission-notification-system"
            } else {
                "permission-system"
            })
        );
        if self.label == "permission-location" {
            detail.push_str("\n\n");
            detail.push_str(&l.text("permission-delegation"));
        }
        if saved {
            detail.push_str("\n\n");
            detail.push_str(&l.text(if private {
                "permission-private"
            } else {
                "permission-save"
            }));
        }
        alert.setInformativeText(&NSString::from_str(&detail));
        let button = |key| alert.addButtonWithTitle(&NSString::from_str(&l.text(key)));
        if saved {
            button("permission-dismiss");
            button("permission-deny");
            button("permission-allow");
        } else {
            button("permission-deny");
            button("permission-once");
        }
        let answer = Rc::new(Cell::new(None));
        self.sheet = Some(Sheet {
            window: alert.window(),
            answer: answer.clone(),
        });
        let completion = RcBlock::new(move |response| {
            let allow = if saved {
                NSAlertThirdButtonReturn
            } else {
                NSAlertSecondButtonReturn
            };
            answer.set(Some(if response == allow {
                Answer::Allow
            } else if saved && response == NSAlertSecondButtonReturn {
                Answer::Deny
            } else {
                Answer::Dismiss
            }));
        });
        alert.beginSheetModalForWindow_completionHandler(parent, Some(&completion));
        None
    }
}

#[derive(Default)]
pub(super) struct Requests(RefCell<Option<Request>>);

impl Requests {
    pub(super) fn handler(self: &Rc<Self>, generation: Rc<Cell<u64>>) -> PermissionHandler {
        SitePermissions::new(Rc::downgrade(self), generation)
    }

    pub(super) fn pending(&self) -> bool {
        self.0.borrow().is_some()
    }

    pub(super) fn poll(
        &self,
        window: &Window,
        current: Option<(&Browser, u64)>,
        name: &str,
        private: bool,
        l: &Localization,
    ) {
        // Release the borrow before calling AppKit or resuming Chromium.
        let Some(mut request) = self.0.take() else {
            return;
        };
        let parent = current.and_then(|(browser, generation)| {
            let frame = browser.main_frame()?;
            request
                .document
                .matches(
                    browser.identifier(),
                    generation,
                    &CefString::from(&frame.url()).to_string(),
                )
                .then(|| native_window(window))
                .flatten()
        });
        match parent.map_or(Some(Answer::Dismiss), |parent| {
            request.poll(&parent, name, private, l)
        }) {
            Some(Answer::Allow)
                if request.label == "permission-location"
                    && !current.is_some_and(|(browser, _)| {
                        same_site_frames(browser, &request.document.origin)
                    }) =>
            {
                request.response.finish(Answer::Dismiss)
            }
            Some(answer) => request.response.finish(answer),
            None => *self.0.borrow_mut() = Some(request),
        }
    }
}

cef::wrap_permission_handler! {
    struct SitePermissions {
        requests: Weak<Requests>,
        generation: Rc<Cell<u64>>,
    }
    impl PermissionHandler {
        fn on_show_permission_prompt(
            &self, browser: Option<&mut Browser>, id: u64, requester: Option<&CefString>,
            mask: u32, callback: Option<&mut PermissionPromptCallback>,
        ) -> i32 {
            let Some(callback) = callback else { return 0 };

            if let Some(requests) = self.requests.upgrade()
                && !requests.pending()
                && let Some(browser) = browser
                && browser.is_popup() == 0
                && let Some(label) = web_label(mask)
                && let Some(site) = requester.and_then(|url| origin(&url.to_string()))
                && (mask != Web::GEOLOCATION.get_raw() || same_site_frames(browser, &site))
                && let Some(frame) = browser.main_frame()
                && origin(&CefString::from(&frame.url()).to_string()).as_ref() == Some(&site)
            {
                requests.0.replace(Some(Request {
                    document: Document { browser: browser.identifier(), generation: self.generation.get(), origin: site },
                    label, response: Response::Web { id, callback: callback.clone() }, sheet: None,
                }));
            } else {
                callback.cont(ResultCode::DISMISS);
            }
            1
        }

        fn on_dismiss_permission_prompt(&self, browser: Option<&mut Browser>, id: u64, _result: ResultCode) {
            if let Some(requests) = self.requests.upgrade()
                && let Some(browser) = browser
            {
                let browser_id = browser.identifier();
                let dismissed = requests.0.borrow_mut().take_if(|request|
                    request.document.browser == browser_id
                        && matches!(request.response, Response::Web { id: pending, .. } if pending == id));
                // End the sheet after releasing the queue borrow. CEF already resolved this callback.
                drop(dismissed);
            }
        }

        fn on_request_media_access_permission(
            &self, browser: Option<&mut Browser>, frame: Option<&mut Frame>,
            requesting_origin: Option<&CefString>, requested_permissions: u32,
            callback: Option<&mut MediaAccessCallback>,
        ) -> i32 {
            let Some(callback) = callback else { return 0 };
            let request = Request::media(browser, frame, requesting_origin, requested_permissions,
                self.generation.get(), callback);
            if let Some(request) = request
                && let Some(requests) = self.requests.upgrade()
                && !requests.pending()
            {
                requests.0.replace(Some(request));
            } else {
                callback.cancel();
            }
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permission_is_bound_to_the_original_document() {
        let doc = Document {
            browser: 42,
            generation: 1,
            origin: origin("https://EXAMPLE.org:443/").unwrap(),
        };
        assert!(doc.matches(42, 1, "https://example.org/call"));
        assert!(!doc.matches(42, 1, "https://example.org.evil.test"));
        assert!(!doc.matches(42, 1, "https://example.org:8443"));
        assert!(!doc.matches(42, 2, "https://example.org/call"));
        assert!(!doc.matches(43, 1, "https://example.org/call"));
    }

    #[test]
    fn reject_opaque_and_insecure_origins() {
        for url in [
            "null",
            "file:///tmp/test",
            "http://localhost.example",
            "http://example.org",
            "data:text/plain,test",
        ] {
            assert_eq!(origin(url), None);
        }
        assert_eq!(
            origin("http://127.0.0.1:8080/a").as_deref(),
            Some("http://127.0.0.1:8080")
        );
    }

    #[test]
    fn only_single_supported_web_requests_can_prompt() {
        let geo = Web::GEOLOCATION.get_raw();
        let notifications = Web::NOTIFICATIONS.get_raw();
        assert_eq!(web_label(geo), Some("permission-location"));
        assert_eq!(web_label(notifications), Some("permission-notifications"));
        for mask in [0, geo | notifications, geo | (1 << 31)] {
            assert_eq!(web_label(mask), None);
        }
    }

    #[test]
    fn never_grant_display_capture_or_unknown_bits() {
        let mic = Media::DEVICE_AUDIO_CAPTURE.get_raw();
        let camera = Media::DEVICE_VIDEO_CAPTURE.get_raw();
        assert_eq!(media_label(mic | camera), Some("permission-both"));
        for mask in [
            0,
            mic | Media::DESKTOP_VIDEO_CAPTURE.get_raw(),
            camera | (1 << 31),
        ] {
            assert_eq!(media_label(mask), None);
        }
    }
}
