use cef::rc::Rc as _;
use cef::sys::cef_event_flags_t as Flags;
use cef::{
    Browser, CefString, ImplBrowser, ImplBrowserHost, ImplFrame, ImplKeyboardHandler, KeyEvent,
    KeyEventType, KeyboardHandler, WrapKeyboardHandler,
};
use std::rc::Rc;
use watra_engine_api::PageEvent;

const ESCAPE_KEY: i32 = 27;

pub(super) fn handler(page_event: Rc<dyn Fn(PageEvent)>, preview: bool) -> KeyboardHandler {
    PageKeyboard::new(page_event, preview)
}

fn is_escape(event: &KeyEvent) -> bool {
    let modifiers = (Flags::EVENTFLAG_SHIFT_DOWN
        | Flags::EVENTFLAG_CONTROL_DOWN
        | Flags::EVENTFLAG_ALT_DOWN
        | Flags::EVENTFLAG_COMMAND_DOWN
        | Flags::EVENTFLAG_IS_REPEAT)
        .0;
    matches!(
        event.type_,
        KeyEventType::RAWKEYDOWN | KeyEventType::KEYDOWN
    ) && event.windows_key_code == ESCAPE_KEY
        && event.modifiers & modifiers == 0
}

cef::wrap_keyboard_handler! {
    struct PageKeyboard {
        page_event: Rc<dyn Fn(PageEvent)>,
        preview: bool,
    }
    impl KeyboardHandler {
        fn on_pre_key_event(
            &self,
            browser: Option<&mut Browser>,
            event: Option<&KeyEvent>,
            _os_event: *mut u8,
            _is_keyboard_shortcut: Option<&mut i32>,
        ) -> i32 {
            if !event.is_some_and(is_escape) {
                return 0;
            }
            let Some(browser) = browser else {
                return 0;
            };
            if let Some(host) = browser.host().filter(|host| host.is_fullscreen() != 0) {
                host.exit_fullscreen(0);
                return 1;
            }
            if self.preview && browser.is_popup() == 0 {
                (self.page_event)(PageEvent::CancelPressed);
                return 1;
            }
            0
        }

        fn on_key_event(
            &self,
            browser: Option<&mut Browser>,
            event: Option<&KeyEvent>,
            _os_event: *mut u8,
        ) -> i32 {
            if !self.preview
                && event.is_some_and(|event| is_escape(event) && event.focus_on_editable_field == 0)
                && let Some(browser) = browser.filter(|browser| browser.is_popup() == 0)
                && let Some(frame) = browser.main_frame()
                && CefString::from(&frame.url()).to_string().starts_with("data:")
            {
                (self.page_event)(PageEvent::CancelPressed);
            }
            0
        }
    }
}
