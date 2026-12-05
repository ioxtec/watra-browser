//! A native search field above the CEF child view.
#![allow(unsafe_code)]

use super::native_overlay::NativeOverlayHost;
use cef::{Browser, ImplBrowser, ImplBrowserHost};
use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::Retained,
    runtime::{NSObject, Sel},
    sel,
};
use objc2_app_kit::{
    NSAccessibility, NSBox, NSBoxType, NSButton, NSColor, NSControl, NSControlTextEditingDelegate,
    NSSearchField, NSSearchFieldDelegate, NSTextField, NSTextFieldDelegate, NSTextInputClient,
    NSTextView, NSTitlePosition,
};
use objc2_foundation::{NSNotification, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString};
use std::{
    cell::{Cell, RefCell},
    ffi::c_void,
    rc::Rc,
};
use watra_engine_cef::{FindEvent, FindResult};

const WIDTH: f64 = 382.;
const HEIGHT: f64 = 42.;
const PAGE_TOP_PADDING: f64 = 14.;

#[derive(Default)]
pub(crate) struct FindSession {
    browser: RefCell<Option<Browser>>,
    query: RefCell<String>,
    result: Cell<Option<FindResult>>,
    last_request: Cell<Option<i32>>,
    document_changed: Cell<bool>,
}

impl FindSession {
    fn attach(&self, browser: &Browser) {
        if self.is_finding_in(browser.identifier()) {
            return;
        }
        self.clear(false);
        *self.browser.borrow_mut() = Some(browser.clone());
    }

    fn clear(&self, refocus: bool) {
        self.query.borrow_mut().clear();
        self.result.set(None);
        self.last_request.set(None);
        self.document_changed.set(false);
        let browser = self.browser.borrow_mut().take();
        if let Some(host) = browser.and_then(|browser| browser.host()) {
            host.stop_finding(1);
            if refocus {
                host.set_focus(1);
            }
        }
    }

    fn search(&self, query: String, forward: bool, repeat: bool) {
        let mut current = self.query.borrow_mut();
        let unchanged = *current == query;
        if self.document_changed.get() || unchanged && (!repeat || query.is_empty()) {
            return;
        }
        current.clone_from(&query);
        drop(current);
        if !unchanged {
            self.result.set(None);
        }
        let host = self.browser.borrow().as_ref().and_then(ImplBrowser::host);
        if let Some(host) = host {
            if query.is_empty() {
                host.stop_finding(1);
            } else {
                host.find(
                    Some(&cef::CefString::from(query.as_str())),
                    i32::from(forward),
                    0,
                    i32::from(unchanged),
                );
            }
        }
    }

    fn is_finding_in(&self, browser_id: i32) -> bool {
        self.browser
            .borrow()
            .as_ref()
            .is_some_and(|browser| browser.identifier() == browser_id)
    }

    pub(crate) fn handle_event(&self, event: FindEvent) {
        match event {
            FindEvent::DocumentChanged { browser_id } if self.is_finding_in(browser_id) => {
                // Stop the search after CEF returns from the load callback.
                self.document_changed.set(true);
            }
            FindEvent::Result(result)
                if self.is_finding_in(result.browser_id)
                    && !self.document_changed.get()
                    && !self.query.borrow().is_empty()
                    && self
                        .last_request
                        .get()
                        .is_none_or(|id| id <= result.request_id) =>
            {
                self.last_request.set(Some(result.request_id));
                self.result.set(Some(result));
            }
            _ => {}
        }
    }
}

struct FindControls {
    panel: Retained<NSBox>,
    field: Retained<NSSearchField>,
    session: Rc<FindSession>,
}

impl FindControls {
    fn close(&self, refocus: bool) {
        self.panel.setHidden(true);
        self.field.setStringValue(&NSString::from_str(""));
        self.session.clear(refocus);
    }

    fn find(&self, forward: bool, repeat: bool) {
        if !self.panel.isHidden() {
            let editor = self.field.currentEditor();
            if editor.as_ref().is_some_and(|editor| {
                editor
                    .clone()
                    .downcast::<NSTextView>()
                    .is_ok_and(|editor| editor.hasMarkedText())
            }) {
                return;
            }
            let query = editor.map_or_else(|| self.field.stringValue(), |editor| editor.string());
            self.session.search(query.to_string(), forward, repeat);
        }
    }
}

define_class! {
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = FindControls]
    struct FindTarget;

    unsafe impl NSObjectProtocol for FindTarget {}
    unsafe impl NSTextFieldDelegate for FindTarget {}
    unsafe impl NSSearchFieldDelegate for FindTarget {}
    #[allow(non_snake_case)]
    unsafe impl NSControlTextEditingDelegate for FindTarget {
        #[unsafe(method(controlTextDidChange:))]
        fn controlTextDidChange(&self, _: &NSNotification) {
            self.ivars().find(true, false);
        }

        #[unsafe(method(control:textView:doCommandBySelector:))]
        unsafe fn control_textView_doCommandBySelector(&self, _: &NSControl, editor: &NSTextView, command: Sel) -> bool {
            if editor.hasMarkedText() {
                false
            } else if command == sel!(cancelOperation:) {
                self.ivars().close(true);
                true
            } else if command == sel!(insertNewline:) {
                self.ivars().find(true, true);
                true
            } else {
                false
            }
        }
    }

    impl FindTarget {
        #[unsafe(method(nextMatch:))]
        fn next_match(&self, _: &NSButton) { self.ivars().find(true, true); }

        #[unsafe(method(previousMatch:))]
        fn previous_match(&self, _: &NSButton) { self.ivars().find(false, true); }

        #[unsafe(method(closeFind:))]
        fn close_find(&self, _: &NSButton) { self.ivars().close(true); }
    }
}

pub(crate) struct FindLabels {
    pub(crate) placeholder: String,
    pub(crate) count: String,
    pub(crate) previous: String,
    pub(crate) next: String,
    pub(crate) close: String,
}

pub(crate) struct NativeFind {
    overlay_host: NativeOverlayHost,
    target: Retained<FindTarget>,
    count: Retained<NSTextField>,
    displayed: Cell<Option<FindResult>>,
}

impl NativeFind {
    pub(crate) unsafe fn new(
        parent: *mut c_void,
        session: Rc<FindSession>,
        labels: &FindLabels,
        mtm: MainThreadMarker,
    ) -> Self {
        let mut overlay_host = unsafe { NativeOverlayHost::new(parent) };
        let panel = NSBox::initWithFrame(NSBox::alloc(mtm), frame(0., 0., WIDTH, HEIGHT));
        panel.setBoxType(NSBoxType::Custom);
        panel.setTitlePosition(NSTitlePosition::NoTitle);
        panel.setContentViewMargins(NSSize::new(0., 0.));
        panel.setBorderWidth(0.);
        panel.setCornerRadius(10.);
        panel.setFillColor(&NSColor::windowBackgroundColor());
        let content = panel
            .contentView()
            .expect("Search panel has a content view");
        let field =
            NSSearchField::initWithFrame(NSSearchField::alloc(mtm), frame(8., 10., 165., 23.));
        field.setPlaceholderString(Some(&NSString::from_str(&labels.placeholder)));
        let count = NSTextField::labelWithString(&NSString::from_str(""), mtm);
        count.setAccessibilityLabel(Some(&NSString::from_str(&labels.count)));
        count.setFrame(frame(181., 12., 92., 20.));
        let target = FindTarget::alloc(mtm).set_ivars(FindControls {
            panel: panel.clone(),
            field: field.clone(),
            session,
        });
        let target: Retained<FindTarget> = unsafe { msg_send![super(target), init] };
        // NativeFind retains the delegate until it removes the search controls.
        unsafe { field.setDelegate(Some(objc2::runtime::ProtocolObject::from_ref(&*target))) };
        content.addSubview(&field);
        content.addSubview(&count);
        for (symbol, label, action, x) in [
            ("↑", labels.previous.as_str(), sel!(previousMatch:), 274.),
            ("↓", labels.next.as_str(), sel!(nextMatch:), 304.),
            ("×", labels.close.as_str(), sel!(closeFind:), 334.),
        ] {
            let button = unsafe {
                NSButton::buttonWithTitle_target_action(
                    &NSString::from_str(symbol),
                    Some(&target),
                    Some(action),
                    mtm,
                )
            };
            button.setAccessibilityLabel(Some(&NSString::from_str(label)));
            button.setFrame(frame(x, 8., 32., 26.));
            content.addSubview(&button);
        }
        panel.setHidden(true);
        overlay_host.add_layer(&panel);
        Self {
            overlay_host,
            target,
            count,
            displayed: Cell::new(None),
        }
    }

    pub(crate) fn focus(&self, browser: &Browser, page_top: f32) {
        let controls = self.target.ivars();
        if controls.session.document_changed.get() {
            self.close();
        }
        controls.session.attach(browser);
        if controls.panel.isHidden() {
            self.overlay_host.raise_layers();
        }
        controls.panel.setHidden(false);
        self.update(page_top);
        if let Some(window) = controls.field.window() {
            window.makeFirstResponder(Some(&controls.field));
            unsafe { controls.field.selectText(None) };
        }
    }

    pub(crate) fn close(&self) {
        self.target.ivars().close(false);
        self.count.setStringValue(&NSString::from_str(""));
        self.displayed.set(None);
    }

    pub(crate) fn step(&self, forward: bool) {
        self.target.ivars().find(forward, true);
    }

    pub(crate) fn is_visible(&self) -> bool {
        !self.target.ivars().panel.isHidden()
    }

    pub(crate) fn raise_if_visible(&self) {
        if self.is_visible() {
            self.overlay_host.raise_layers();
        }
    }

    pub(crate) fn update(&self, page_top: f32) {
        let controls = self.target.ivars();
        if controls.session.document_changed.get() {
            self.close();
            return;
        }
        if controls.panel.isHidden() {
            return;
        }
        if let Some(parent) = unsafe { controls.panel.superview() } {
            let bounds = parent.bounds();
            let top = f64::from(page_top) + PAGE_TOP_PADDING;
            let y = if parent.isFlipped() {
                bounds.origin.y + top
            } else {
                bounds.origin.y + bounds.size.height - top - HEIGHT
            };
            let rect = frame(
                bounds.origin.x + bounds.size.width - WIDTH - 18.,
                y,
                WIDTH,
                HEIGHT,
            );
            if controls.panel.frame() != rect {
                controls.panel.setFrame(rect);
            }
        }
        let result = controls.session.result.get();
        if self.displayed.replace(result) != result {
            let display = match result {
                Some(result) if result.ordinal > 0 => {
                    format!("{} / {}", result.ordinal, result.count)
                }
                Some(result) => result.count.max(0).to_string(),
                None => String::new(),
            };
            self.count.setStringValue(&NSString::from_str(&display));
        }
    }
}

impl Drop for NativeFind {
    fn drop(&mut self) {
        let controls = self.target.ivars();
        unsafe { controls.field.setDelegate(None) };
    }
}

fn frame(x: f64, y: f64, width: f64, height: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(width, height))
}
