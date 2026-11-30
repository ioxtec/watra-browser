// AppKit child windows can reorder their views after GPUI renders, so overlays
// are registered here and explicitly raised above the CEF browser surface.
#![allow(unsafe_code)]

use objc2::rc::Retained;
use objc2_app_kit::{NSView, NSWindowOrderingMode};
use std::ffi::c_void;

pub(crate) struct NativeOverlayHost {
    parent: Retained<NSView>,
    layers: Vec<Retained<NSView>>,
}

impl NativeOverlayHost {
    /// Creates a reusable native layer host attached to the GPUI window view.
    pub(crate) unsafe fn new(parent: *mut c_void) -> Self {
        let parent = unsafe { Retained::<NSView>::retain(parent.cast()) }
            .expect("GPUI must provide a live AppKit content view");
        Self {
            parent,
            layers: Vec::new(),
        }
    }

    /// Adds a native view to the overlay stack and keeps it alive with its host.
    pub(crate) fn add_layer(&mut self, view: &NSView) {
        self.parent
            .addSubview_positioned_relativeTo(view, NSWindowOrderingMode::Above, None);
        // SAFETY: AppKit retains the child view and the caller also owns it.
        let retained = unsafe {
            Retained::<NSView>::retain(view as *const NSView as *mut NSView)
                .expect("registered overlay view must remain alive")
        };
        self.layers.push(retained);
    }

    /// Restores registered overlay order after CEF attaches or reorders its view.
    pub(crate) fn raise_layers(&self) {
        for layer in &self.layers {
            self.parent
                .addSubview_positioned_relativeTo(layer, NSWindowOrderingMode::Above, None);
        }
    }
}

impl Drop for NativeOverlayHost {
    fn drop(&mut self) {
        for layer in &self.layers {
            layer.removeFromSuperview();
        }
    }
}
