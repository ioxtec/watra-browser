// The native address field is an Objective-C target-action bridge.
#![allow(unsafe_code)]

use super::native_overlay::NativeOverlayHost;
use crate::{
    address_input::navigation_target, address_layout, diagnostics, renderer_host::RendererLayout,
};
use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, rc::Retained,
    runtime::NSObject, sel,
};
use objc2_app_kit::{
    NSAutoresizingMaskOptions, NSBezelStyle, NSBox, NSBoxType, NSButton, NSColor, NSEventType,
    NSFocusRingType, NSFont, NSTextField, NSTitlePosition, NSView,
};
use objc2_foundation::{NSObjectProtocol, NSPoint, NSRange, NSRect, NSSize, NSString};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

pub struct AddressState {
    pending_navigation: Rc<RefCell<Option<String>>>,
    editing: Rc<Cell<bool>>,
    submit_requested: Rc<Cell<bool>>,
}
define_class! {
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = AddressState]
    struct AddressTarget;
    unsafe impl NSObjectProtocol for AddressTarget {}
    impl AddressTarget {
        #[unsafe(method(submit:))]
        fn submit(&self, sender: &NSTextField) {
            self.navigate(sender);
        }

        #[unsafe(method(submitButton:))]
        fn submit_button(&self, _sender: &NSButton) {
            self.ivars().submit_requested.set(true);
        }

        #[unsafe(method(closeEditor:))]
        fn close_editor(&self, _sender: &NSButton) {
            self.ivars().editing.set(false);
        }
    }
}

impl AddressTarget {
    fn navigate(&self, sender: &NSTextField) {
        // AppKit may send the control action when editing ends; only Return submits.
        let mtm = MainThreadMarker::new().expect("Address submission requires the main thread");
        let application = objc2_app_kit::NSApplication::sharedApplication(mtm);
        let Some(event) = application.currentEvent() else {
            diagnostics::event("address.action.ignored event=none");
            return;
        };
        let event_type = event.r#type();
        if event_type != NSEventType::KeyDown {
            diagnostics::event(&format!("address.action.ignored event_type={event_type:?}"));
            return;
        }
        if !matches!(event.keyCode(), 36 | 76) {
            diagnostics::event("address.action.ignored key=other");
            return;
        }
        diagnostics::event("address.submit.enter");
        let Some(destination) = navigation_target(&sender.stringValue().to_string()) else {
            return;
        };
        self.ivars()
            .pending_navigation
            .replace(Some(destination.to_string()));
        self.ivars().editing.set(false);
    }
}

#[derive(Clone)]
pub(crate) struct AddressLabels {
    pub(crate) placeholder: String,
    pub(crate) submit_hint: String,
    pub(crate) go: String,
}

pub(crate) struct AddressEditor {
    field: Retained<NSTextField>,
    panel_extension: Retained<NSBox>,
    site_label: Retained<NSTextField>,
    lock_label: Retained<NSTextField>,
    submit_hint: Retained<NSTextField>,
    go_button: Retained<NSButton>,
    close_button: Retained<NSButton>,
    overlay_host: NativeOverlayHost,
    _target: Retained<AddressTarget>,
    editing: Rc<Cell<bool>>,
    submit_requested: Rc<Cell<bool>>,
    layout: Cell<RendererLayout>,
}
impl AddressEditor {
    pub(crate) unsafe fn new(
        parent: *mut std::ffi::c_void,
        pending_navigation: Rc<RefCell<Option<String>>>,
        editing: Rc<Cell<bool>>,
        labels: AddressLabels,
        layout: RendererLayout,
    ) -> Self {
        let mtm = MainThreadMarker::new().expect("Address field requires the main thread");
        let mut overlay_host = unsafe { NativeOverlayHost::new(parent) };
        let panel_extension = NSBox::initWithFrame(NSBox::alloc(mtm), NSRect::default());
        panel_extension.setBoxType(NSBoxType::Custom);
        panel_extension.setTitlePosition(NSTitlePosition::NoTitle);
        panel_extension.setTransparent(false);
        panel_extension.setBorderWidth(0.);
        panel_extension.setCornerRadius(18.);
        panel_extension.setFillColor(&NSColor::colorWithSRGBRed_green_blue_alpha(
            0x2b as f64 / 255.,
            0x2d as f64 / 255.,
            0x31 as f64 / 255.,
            1.,
        ));
        panel_extension.setHidden(true);
        overlay_host.add_layer(&panel_extension);

        // AppKit labels and buttons keep the whole expanded editor above CEF.
        let site_label = NSTextField::labelWithString(&NSString::from_str("◎"), mtm);
        site_label.setTextColor(Some(&NSColor::colorWithSRGBRed_green_blue_alpha(
            0.62, 0.66, 0.71, 1.,
        )));
        site_label.setFont(Some(&NSFont::systemFontOfSize(15.)));
        site_label.setHidden(true);
        overlay_host.add_layer(&site_label);

        let lock_label = NSTextField::labelWithString(&NSString::from_str("🔒"), mtm);
        lock_label.setFont(Some(&NSFont::systemFontOfSize(12.)));
        lock_label.setHidden(true);
        overlay_host.add_layer(&lock_label);

        let submit_hint =
            NSTextField::labelWithString(&NSString::from_str(&labels.submit_hint), mtm);
        submit_hint.setTextColor(Some(&NSColor::colorWithSRGBRed_green_blue_alpha(
            0.62, 0.66, 0.71, 1.,
        )));
        submit_hint.setFont(Some(&NSFont::systemFontOfSize(13.)));
        submit_hint.setHidden(true);
        overlay_host.add_layer(&submit_hint);

        let submit_requested = Rc::new(Cell::new(false));

        let field = NSTextField::textFieldWithString(&NSString::from_str(""), mtm);
        field.setPlaceholderString(Some(&NSString::from_str(&labels.placeholder)));
        field.setBezeled(false);
        field.setBordered(false);
        field.setFocusRingType(NSFocusRingType::None);
        field.setDrawsBackground(false);
        // Keep the editor aligned with the floating address panel as the window grows.
        field.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewMinYMargin,
        );
        field.setTextColor(Some(&NSColor::colorWithSRGBRed_green_blue_alpha(
            0.90, 0.91, 0.92, 1.,
        )));
        field.setFont(Some(&NSFont::systemFontOfSize(13.)));
        field.setHidden(true);
        let target = AddressTarget::alloc(mtm).set_ivars(AddressState {
            pending_navigation,
            editing: editing.clone(),
            submit_requested: submit_requested.clone(),
        });
        let target: Retained<AddressTarget> = unsafe { msg_send![super(target), init] };
        unsafe {
            field.setTarget(Some(&target));
            field.setAction(Some(sel!(submit:)));
        }
        let go_button = unsafe {
            NSButton::buttonWithTitle_target_action(
                &NSString::from_str(&labels.go),
                Some(&*target),
                Some(sel!(submitButton:)),
                mtm,
            )
        };
        go_button.setBezelStyle(NSBezelStyle::Push);
        go_button.setFont(Some(&NSFont::systemFontOfSize(14.)));
        go_button.setHidden(true);
        overlay_host.add_layer(&go_button);

        let close_button = unsafe {
            NSButton::buttonWithTitle_target_action(
                &NSString::from_str("×"),
                Some(&*target),
                Some(sel!(closeEditor:)),
                mtm,
            )
        };
        close_button.setBezelStyle(NSBezelStyle::Circular);
        close_button.setBordered(false);
        close_button.setFont(Some(&NSFont::systemFontOfSize(14.)));
        close_button.setHidden(true);
        overlay_host.add_layer(&close_button);
        overlay_host.add_layer(&field);

        Self {
            field,
            panel_extension,
            site_label,
            lock_label,
            submit_hint,
            go_button,
            close_button,
            overlay_host,
            _target: target,
            editing,
            submit_requested,
            layout: Cell::new(layout),
        }
    }
    pub(crate) fn update_layout(&self, layout: RendererLayout) {
        self.layout.set(layout);
        self.update_frame();
    }
    pub(crate) fn update_frame(&self) {
        if self.submit_requested.replace(false) {
            self.navigate_current_value();
        }

        // Use live AppKit bounds rather than a potentially stale GPUI viewport during drag.
        let Some(parent) = (unsafe { self.field.superview() }) else {
            return;
        };
        let bounds = parent.bounds();
        let layout = self.layout.get();
        let sidebar_width = if layout.sidebar_open {
            layout.sidebar_width
        } else {
            0.
        };
        let bar = address_layout::address_bar(bounds.size.width as f32, sidebar_width);
        let panel = address_layout::address_editor(bar);
        let native_y = |top: f32, height: f32| {
            if parent.isFlipped() {
                bounds.origin.y + top as f64
            } else {
                bounds.origin.y + bounds.size.height - (top + height) as f64
            }
        };
        let extension_frame = NSRect::new(
            NSPoint::new(
                bounds.origin.x + panel.left as f64,
                native_y(panel.top, panel.height),
            ),
            NSSize::new(panel.width as f64, panel.height as f64),
        );
        if self.panel_extension.frame() != extension_frame {
            self.panel_extension.setFrame(extension_frame);
        }

        // Match the idle text origin while leaving room for the editor actions.
        let secure = self.field.stringValue().to_string().starts_with("https://");
        let text_left = bar.text_left(secure);
        let go_left = panel.right() - 110.;
        let frame = NSRect::new(
            NSPoint::new(bounds.origin.x + text_left as f64, native_y(20., 34.)),
            NSSize::new((go_left - 16. - text_left).max(80.) as f64, 34.),
        );
        // Setting an unchanged frame can invalidate AppKit cursor rectangles.
        let current = self.field.frame();
        if current.origin.x != frame.origin.x
            || current.origin.y != frame.origin.y
            || current.size.width != frame.size.width
            || current.size.height != frame.size.height
        {
            self.field.setFrame(frame);
        }

        // Keep the actions beside the address and the hint on a quieter second row.
        self.site_label.setFrame(NSRect::new(
            NSPoint::new(bounds.origin.x + (bar.left + 8.) as f64, native_y(25., 24.)),
            NSSize::new(16., 24.),
        ));
        self.lock_label.setFrame(NSRect::new(
            NSPoint::new(
                bounds.origin.x + (bar.left + 32.) as f64,
                native_y(25., 24.),
            ),
            NSSize::new(16., 24.),
        ));
        self.submit_hint.setFrame(NSRect::new(
            NSPoint::new(
                bounds.origin.x + (panel.right() - 196.) as f64,
                native_y(63., 24.),
            ),
            NSSize::new(180., 24.),
        ));
        self.go_button.setFrame(NSRect::new(
            NSPoint::new(bounds.origin.x + go_left as f64, native_y(20., 34.)),
            NSSize::new(64., 34.),
        ));
        self.close_button.setFrame(NSRect::new(
            NSPoint::new(
                bounds.origin.x + (panel.right() - 36.) as f64,
                native_y(25., 24.),
            ),
            NSSize::new(24., 24.),
        ));

        let hidden = !self.editing.get();
        let field_was_hidden = self.field.isHidden();
        for view in [
            &*self.panel_extension as &NSView,
            &*self.site_label,
            &*self.submit_hint,
            &*self.go_button,
            &*self.close_button,
            &*self.field,
        ] {
            if view.isHidden() != hidden {
                view.setHidden(hidden);
            }
        }
        self.lock_label.setHidden(hidden || !secure);
        if !hidden {
            self.overlay_host.raise_layers();
        }
        if field_was_hidden != hidden {
            diagnostics::event(if hidden {
                "address.native_field.hidden"
            } else {
                "address.native_field.visible"
            });
        }
    }
    pub(crate) fn set_url(&self, url: &str) {
        self.field.setStringValue(&NSString::from_str(url));
    }
    fn navigate_current_value(&self) {
        let Some(destination) = navigation_target(&self.field.stringValue().to_string()) else {
            return;
        };
        self._target
            .ivars()
            .pending_navigation
            .replace(Some(destination.to_string()));
        self.editing.set(false);
    }
    pub(crate) fn focus(&self) {
        diagnostics::event("address.focus.begin");
        self.update_frame();
        if let Some(window) = self.field.window() {
            let focused = window.makeFirstResponder(Some(&self.field));
            diagnostics::event(if focused {
                "address.focus.first_responder_set"
            } else {
                "address.focus.first_responder_rejected"
            });
            if focused {
                if let Some(editor) = self.field.currentEditor() {
                    let length = self.field.stringValue().length();
                    editor.setSelectedRange(NSRange::new(0, length));
                    diagnostics::event("address.focus.text_selected");
                } else {
                    diagnostics::event("address.focus.editor_unavailable");
                }
            }
        } else {
            diagnostics::event("address.focus.no_window");
        }
    }
}
