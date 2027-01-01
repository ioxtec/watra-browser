//! Sparkle runs on the AppKit thread and only ships in release bundles.
#![allow(unsafe_code)]

use block2::Block;
use objc2::{
    DefinedClass, MainThreadOnly, define_class, msg_send,
    rc::{Allocated, Retained, Weak},
    runtime::{AnyClass, AnyObject},
};
use objc2_foundation::{NSBundle, NSObject, NSObjectProtocol, NSString, ns_string};
use std::cell::{OnceCell, RefCell};

use objc2_app_kit::{NSButton, NSView};
use objc2_foundation::{NSPoint, NSRect, NSSize};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

// Sparkle 2.11 declares SPUUserUpdateChoiceInstall as NSInteger(1).
const SKIP: isize = 0;
const INSTALL: isize = 1;

#[derive(Default)]
struct UpdateState {
    available: Option<String>,
    requested: Option<String>,
    restart: bool,
}

impl UpdateState {
    fn accept(&mut self, version: &str, user_initiated: bool, application: bool) -> bool {
        let requested = self.requested.take();
        self.restart = user_initiated && application && requested.as_deref() == Some(version);
        self.restart
    }

    fn finish(&mut self) {
        self.requested = None;
        self.restart = false;
    }
}

#[derive(Default)]
struct DriverState {
    updater: OnceCell<Weak<AnyObject>>,
    update: RefCell<UpdateState>,
}

// The class is registered only after the signed, embedded Sparkle bundle loads.
objc2::extern_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    struct SPUStandardUserDriver;
);

define_class! {
    #[unsafe(super(SPUStandardUserDriver))]
    #[thread_kind = MainThreadOnly]
    #[ivars = DriverState]
    struct WatraUpdateDriver;

    unsafe impl NSObjectProtocol for WatraUpdateDriver {}

    impl WatraUpdateDriver {
        #[unsafe(method(updater:didFindValidUpdate:))]
        fn found(&self, _updater: &AnyObject, item: &AnyObject) {
            // SAFETY: Sparkle supplies an SUAppcastItem for this callback.
            let version: Retained<NSString> = unsafe { msg_send![item, versionString] };
            self.ivars().update.borrow_mut().available = Some(version.to_string());
        }

        #[unsafe(method(updaterDidNotFindUpdate:error:))]
        fn current(&self, _updater: &AnyObject, _error: Option<&AnyObject>) {
            *self.ivars().update.borrow_mut() = UpdateState::default();
        }

        #[unsafe(method(installFromSidebar:))]
        fn install(&self, _sender: &NSButton) {
            let Some(updater) = self.ivars().updater.get().and_then(Weak::load) else { return };
            // SAFETY: The weak reference points to the live SPUUpdater.
            unsafe {
                let busy: bool = msg_send![&*updater, sessionInProgress];
                if busy { return; }
                let version = self.ivars().update.borrow().available.clone();
                self.ivars().update.borrow_mut().requested = version;
                let _: () = msg_send![&*updater, checkForUpdates];
            }
        }

        #[unsafe(method(showUpdateFoundWithAppcastItem:state:reply:))]
        fn offer(&self, item: &AnyObject, state: &AnyObject, reply: &Block<dyn Fn(isize)>) {
            // SAFETY: SPUUserDriver supplies SUAppcastItem, SPUUserUpdateState and a choice block.
            unsafe {
                let version: Retained<NSString> = msg_send![item, versionString];
                let kind: Retained<NSString> = msg_send![item, installationType];
                let info: bool = msg_send![item, isInformationOnlyUpdate];
                let manual: bool = msg_send![state, userInitiated];
                let accepted = self.ivars().update.borrow_mut().accept(
                    &version.to_string(), manual, !info && kind.to_string() == "application"
                );
                if accepted {
                    let _: () = msg_send![super(self), dismissUpdateInstallation];
                    reply.call((INSTALL,));
                } else {
                    let _: () = msg_send![super(self), showUpdateFoundWithAppcastItem: item,
                        state: state, reply: reply];
                }
            }
        }

        #[unsafe(method(updater:userDidMakeChoice:forUpdate:state:))]
        fn choice(&self, _updater: &AnyObject, choice: isize, _item: &AnyObject, _state: &AnyObject) {
            let mut update = self.ivars().update.borrow_mut();
            update.restart = choice == INSTALL;
            if choice == SKIP { update.available = None; }
        }

        #[unsafe(method(showReadyToInstallAndRelaunch:))]
        fn ready(&self, reply: &Block<dyn Fn(isize)>) {
            // Only a sidebar click or an explicit Install in Sparkle authorizes relaunch.
            let approved = std::mem::take(&mut self.ivars().update.borrow_mut().restart);
            if approved {
                reply.call((INSTALL,));
            } else {
                // SAFETY: Preserve the standard prompt for unattended checks.
                unsafe { let _: () = msg_send![super(self), showReadyToInstallAndRelaunch: reply]; }
            }
        }

        #[unsafe(method(updater:didFinishUpdateCycleForUpdateCheck:error:))]
        fn finished(&self, _updater: &AnyObject, _check: isize, _error: Option<&AnyObject>) {
            self.ivars().update.borrow_mut().finish();
        }
    }
}

pub(crate) struct Updater {
    driver: Retained<WatraUpdateDriver>,
    controller: Retained<AnyObject>,
    button: Retained<NSButton>,
}

impl gpui::Global for Updater {}

impl Updater {
    pub(crate) fn start(label: &str) -> Option<Self> {
        let main = NSBundle::mainBundle();
        main.objectForInfoDictionaryKey(ns_string!("SUPublicEDKey"))?;
        let path = NSString::from_str(&format!(
            "{}/Sparkle.framework",
            main.privateFrameworksPath()?
        ));
        let bundle = NSBundle::bundleWithPath(&path)?;
        // SAFETY: Load the bundled framework from the main app on the AppKit thread.
        // The application global retains the controller for the application lifetime.
        unsafe {
            if !bundle.load() {
                return None;
            }
            AnyClass::get(c"SPUStandardUserDriver")?;
            let class = AnyClass::get(c"SPUUpdater")?;
            let obj: Allocated<AnyObject> = msg_send![class, alloc];
            let mtm = objc2::MainThreadMarker::new()?;
            let driver = WatraUpdateDriver::alloc(mtm).set_ivars(DriverState::default());
            let driver: Retained<WatraUpdateDriver> = msg_send![super(driver),
                initWithHostBundle: &*main, delegate: Option::<&AnyObject>::None];
            let controller: Retained<AnyObject> = msg_send![obj,
                initWithHostBundle: &*main, applicationBundle: &*main,
                userDriver: &*driver, delegate: &*driver];
            driver
                .ivars()
                .updater
                .set(Weak::from_retained(&controller))
                .ok()?;
            let started: bool = msg_send![&*controller, startUpdater: std::ptr::null_mut::<*mut objc2_foundation::NSError>()];
            if !started {
                return None;
            }
            // AppKit provides hit testing and accessibility over the GPUI artwork.
            let button = NSButton::new(mtm);
            button.setTitle(&NSString::from_str(label));
            button.setBordered(false);
            button.setTransparent(true);
            button.setHidden(true);
            button.setTarget(Some(&driver));
            button.setAction(Some(objc2::sel!(installFromSidebar:)));
            Some(Self {
                controller,
                button,
                driver,
            })
        }
    }

    pub(crate) fn available(&self) -> bool {
        self.driver.ivars().update.borrow().available.is_some() && self.idle()
    }

    fn idle(&self) -> bool {
        // SAFETY: Only offer the action when Sparkle can start a fresh session.
        let busy: bool = unsafe { msg_send![&*self.controller, sessionInProgress] };
        !busy
    }

    pub(crate) fn available_version(&self) -> Option<String> {
        self.driver.ivars().update.borrow().available.clone()
    }

    pub(crate) fn set_visible(&self, visible: bool) {
        if self.button.isHidden() == visible {
            self.button.setHidden(!visible);
        }
    }

    pub(crate) fn position(&self, window: &gpui::Window, bounds: gpui::Bounds<gpui::Pixels>) {
        let Ok(handle) = HasWindowHandle::window_handle(window) else {
            return;
        };
        let RawWindowHandle::AppKit(raw) = handle.as_raw() else {
            return;
        };
        // SAFETY: GPUI keeps the AppKit view alive throughout this paint pass.
        let parent = unsafe { &*raw.ns_view.as_ptr().cast::<NSView>() };
        if self.button.window().is_none() {
            parent.addSubview(&self.button);
        }
        let points = |value: gpui::Pixels| f64::from(f32::from(value));
        let size = NSSize::new(points(bounds.size.width), points(bounds.size.height));
        let mut y = points(bounds.origin.y);
        if !parent.isFlipped() {
            y = parent.bounds().size.height - y - size.height;
        }
        let frame = NSRect::new(NSPoint::new(points(bounds.origin.x), y), size);
        if self.button.frame() != frame {
            self.button.setFrame(frame);
        }
    }

    pub(crate) fn check(&self) {
        // SAFETY: The receiver is a live SPUUpdater.
        unsafe {
            let _: () = msg_send![&*self.controller, checkForUpdates];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::UpdateState;

    #[test]
    fn sidebar_approval_is_specific_to_one_interactive_application_offer() {
        for (version, manual, app, expected) in [
            ("2", true, true, true),
            ("3", true, true, false),
            ("2", false, true, false),
            ("2", true, false, false),
        ] {
            let mut state = UpdateState {
                requested: Some("2".into()),
                ..Default::default()
            };
            assert_eq!(state.accept(version, manual, app), expected);
            assert_eq!(state.restart, expected);
            assert!(!state.accept("2", true, true));
        }
    }

    #[test]
    fn cancelled_check_cannot_authorize_a_later_restart() {
        let mut state = UpdateState {
            requested: Some("2".into()),
            ..Default::default()
        };
        state.finish();
        assert!(!state.accept("2", true, true));
        state.restart = true;
        state.finish();
        assert!(!state.restart);
    }
}
