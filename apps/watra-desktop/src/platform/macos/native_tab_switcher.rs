//! Captures the tab-switcher chord before AppKit dispatches it to the embedded browser.
#![allow(unsafe_code)]

use super::window_chrome::{front_native_window, native_window};
use block2::RcBlock;
use gpui::Window;
use objc2::{rc::Retained, runtime::AnyObject};
use objc2_app_kit::{NSEvent, NSEventMask, NSEventModifierFlags, NSEventType};
use std::{cell::RefCell, ptr::NonNull, rc::Rc};

const TAB_KEY: u16 = 48;
const ESCAPE_KEY: u16 = 53;

pub(crate) enum SwitcherKey {
    Cycle { forward: bool },
    Confirm,
    Cancel,
}

#[derive(Default)]
struct Requests {
    tracking_chord: bool,
    keys: Vec<SwitcherKey>,
}

pub(crate) struct NativeTabSwitcher {
    monitor: Retained<AnyObject>,
    requests: Rc<RefCell<Requests>>,
    browser_window_number: isize,
}

impl NativeTabSwitcher {
    pub(crate) fn attach(window: &Window) -> Option<Self> {
        let parent = native_window(window)?;
        let browser_window_number = parent.windowNumber();
        let requests = Rc::new(RefCell::new(Requests::default()));
        let pending = Rc::clone(&requests);
        let callback = RcBlock::new(move |event: NonNull<NSEvent>| {
            // SAFETY: AppKit retains the current event until the local monitor returns.
            let native = unsafe { event.as_ref() };
            let event_window = native.windowNumber();
            if event_window != browser_window_number
                && (event_window != 0
                    || front_native_window()
                        .is_none_or(|window| window.windowNumber() != browser_window_number))
            {
                return event.as_ptr();
            }
            if parent.attachedSheet().is_some() {
                return event.as_ptr();
            }
            let mut requests = pending.borrow_mut();
            if handle_key(&mut requests, native) {
                std::ptr::null_mut()
            } else {
                event.as_ptr()
            }
        });
        // SAFETY: this is a local monitor. It runs on the app's main thread with its events.
        let monitor = unsafe {
            NSEvent::addLocalMonitorForEventsMatchingMask_handler(
                NSEventMask::KeyDown | NSEventMask::FlagsChanged,
                &callback,
            )
        }?;
        Some(Self {
            monitor,
            requests,
            browser_window_number,
        })
    }

    pub(crate) fn drain(&self) -> Vec<SwitcherKey> {
        let mut requests = self.requests.borrow_mut();
        if (requests.tracking_chord || !requests.keys.is_empty())
            && front_native_window()
                .is_none_or(|window| window.windowNumber() != self.browser_window_number)
        {
            requests.tracking_chord = false;
            requests.keys.clear();
            requests.keys.push(SwitcherKey::Cancel);
        }
        std::mem::take(&mut requests.keys)
    }
}

impl Drop for NativeTabSwitcher {
    fn drop(&mut self) {
        // SAFETY: this token was returned by AppKit and is removed only once.
        unsafe { NSEvent::removeMonitor(&self.monitor) };
    }
}

fn handle_key(requests: &mut Requests, event: &NSEvent) -> bool {
    let modifiers = event.modifierFlags();
    let control = modifiers.contains(NSEventModifierFlags::Control);
    if event.r#type() == NSEventType::FlagsChanged {
        if requests.tracking_chord && !control {
            requests.tracking_chord = false;
            requests.keys.push(SwitcherKey::Confirm);
        }
        return false;
    }
    let reserved = NSEventModifierFlags::Command | NSEventModifierFlags::Option;
    if event.keyCode() == TAB_KEY && control && !modifiers.intersects(reserved) {
        requests.tracking_chord = true;
        requests.keys.push(SwitcherKey::Cycle {
            forward: !modifiers.contains(NSEventModifierFlags::Shift),
        });
        return true;
    }
    if requests.tracking_chord {
        requests.tracking_chord = false;
        requests.keys.push(SwitcherKey::Cancel);
        return event.keyCode() == ESCAPE_KEY;
    }
    false
}
