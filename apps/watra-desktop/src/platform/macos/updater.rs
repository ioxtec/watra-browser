//! Sparkle runs on the AppKit thread and only ships in release bundles.
#![allow(unsafe_code)]

use objc2::{
    msg_send,
    rc::{Allocated, Retained},
    runtime::{AnyClass, AnyObject},
};
use objc2_foundation::{NSBundle, NSString, ns_string};

pub(crate) struct Updater(Retained<AnyObject>);

impl Updater {
    pub(crate) fn start() -> Option<Self> {
        let main = NSBundle::mainBundle();
        main.objectForInfoDictionaryKey(ns_string!("SUPublicEDKey"))?;
        let path = NSString::from_str(&format!(
            "{}/Sparkle.framework",
            main.privateFrameworksPath()?
        ));
        let bundle = NSBundle::bundleWithPath(&path)?;
        // SAFETY: Load the bundled framework from the main app on the AppKit thread.
        // The menu action retains the controller for the application lifetime.
        unsafe {
            if !bundle.load() {
                return None;
            }
            let class = AnyClass::get(c"SPUStandardUpdaterController")?;
            let obj: Allocated<AnyObject> = msg_send![class, alloc];
            let controller: Retained<AnyObject> = msg_send![obj,
                initWithStartingUpdater: true, updaterDelegate: Option::<&AnyObject>::None,
                userDriverDelegate: Option::<&AnyObject>::None];
            Some(Self(controller))
        }
    }

    pub(crate) fn check(&self) {
        // SAFETY: The receiver is a live SPUStandardUpdaterController.
        unsafe {
            let _: () = msg_send![&*self.0, checkForUpdates: Option::<&AnyObject>::None];
        }
    }
}
