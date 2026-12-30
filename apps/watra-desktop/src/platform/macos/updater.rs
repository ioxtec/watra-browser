//! Sparkle runs on the AppKit thread and only ships in release bundles.
#![allow(unsafe_code)]

use objc2::{
    DefinedClass, MainThreadOnly, define_class, msg_send,
    rc::{Allocated, Retained},
    runtime::{AnyClass, AnyObject},
};
use objc2_foundation::{NSBundle, NSObject, NSObjectProtocol, NSString, ns_string};
use std::cell::Cell;

use objc2_app_kit::{NSButton, NSView};
use objc2_foundation::{NSPoint, NSRect, NSSize};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

define_class! {
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Cell<bool>]
    struct WatraUpdateDelegate;

    unsafe impl NSObjectProtocol for WatraUpdateDelegate {}

    impl WatraUpdateDelegate {
        #[unsafe(method(updater:didFindValidUpdate:))]
        fn found(&self, _updater: &AnyObject, _item: &AnyObject) {
            self.ivars().set(true);
        }

        #[unsafe(method(updaterDidNotFindUpdate:error:))]
        fn current(&self, _updater: &AnyObject, _error: Option<&AnyObject>) {
            self.ivars().set(false);
        }
    }
}

pub(crate) struct Updater {
    delegate: Retained<WatraUpdateDelegate>,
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
            let class = AnyClass::get(c"SPUStandardUpdaterController")?;
            let obj: Allocated<AnyObject> = msg_send![class, alloc];
            let mtm = objc2::MainThreadMarker::new()?;
            let delegate = WatraUpdateDelegate::alloc(mtm).set_ivars(Cell::new(false));
            let delegate: Retained<WatraUpdateDelegate> = msg_send![super(delegate), init];
            let controller: Retained<AnyObject> = msg_send![obj,
                initWithStartingUpdater: true, updaterDelegate: &*delegate,
                userDriverDelegate: Option::<&AnyObject>::None];
            // AppKit provides hit testing and accessibility over the GPUI artwork.
            let button = NSButton::new(mtm);
            button.setTitle(&NSString::from_str(label));
            button.setBordered(false);
            button.setTransparent(true);
            button.setHidden(true);
            button.setTarget(Some(&controller));
            button.setAction(Some(objc2::sel!(checkForUpdates:)));
            Some(Self {
                controller,
                button,
                delegate,
            })
        }
    }

    pub(crate) fn available(&self) -> bool {
        self.delegate.ivars().get()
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
        // SAFETY: The receiver is a live SPUStandardUpdaterController.
        unsafe {
            let _: () = msg_send![&*self.controller, checkForUpdates: Option::<&AnyObject>::None];
        }
    }
}
