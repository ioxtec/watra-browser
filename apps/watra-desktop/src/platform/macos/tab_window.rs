// AppKit retains the CEF view while its original parent stays owned by GPUI.
#![allow(unsafe_code)]

use crate::session_store::{SavedTabWindow, WindowFrame};
use objc2::{MainThreadMarker, rc::Retained};
use objc2_app_kit::{
    NSBackingStoreType, NSScreen, NSView, NSWindow, NSWindowStyleMask, NSWindowTabbingMode,
};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};

pub(super) fn capture(window: &NSWindow) -> WindowFrame {
    let rect = window.frame();
    WindowFrame {
        x: rect.origin.x.round() as i32,
        y: rect.origin.y.round() as i32,
        width: rect.size.width.round() as u32,
        height: rect.size.height.round() as u32,
    }
}

pub(super) fn restore(window: &NSWindow, frame: WindowFrame) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let point = NSPoint::new(f64::from(frame.x), f64::from(frame.y));
    let screen = NSScreen::screens(mtm)
        .iter()
        .find(|s| {
            let r = s.frame();
            point.x >= r.origin.x
                && point.x < r.origin.x + r.size.width
                && point.y >= r.origin.y
                && point.y < r.origin.y + r.size.height
        })
        .or_else(|| window.screen());
    let Some(screen) = screen else { return };
    let area = screen.visibleFrame();
    let min = window.minSize();
    let width = f64::from(frame.width).max(min.width).min(area.size.width);
    let height = f64::from(frame.height)
        .max(min.height)
        .min(area.size.height);
    let origin = NSPoint::new(
        point
            .x
            .max(area.origin.x)
            .min(area.origin.x + area.size.width - width),
        point
            .y
            .max(area.origin.y)
            .min(area.origin.y + area.size.height - height),
    );
    window.setFrame_display(NSRect::new(origin, NSSize::new(width, height)), true);
}

pub(super) struct TabWindow {
    pub id: u64,
    pub window: Retained<NSWindow>,
    parent: Retained<NSView>,
    view: Retained<NSView>,
    pub main_hidden: bool,
    title: String,
}

impl TabWindow {
    pub fn open(
        id: u64,
        view: Retained<NSView>,
        saved: Option<WindowFrame>,
        title: &str,
    ) -> Option<Self> {
        let mtm = MainThreadMarker::new()?;
        let parent = unsafe { view.superview() }?;
        let main = parent.window()?;
        let mut frame = capture(&main);
        frame.x = frame.x.saturating_add(40);
        frame.y = frame.y.saturating_sub(40);
        frame.width = frame.width.saturating_sub(240).max(480);
        let style = NSWindowStyleMask::Titled
            | NSWindowStyleMask::Closable
            | NSWindowStyleMask::Resizable
            | NSWindowStyleMask::Miniaturizable;
        // The retained Rust handle owns the window even after the close button is pressed.
        let window = unsafe {
            let w = NSWindow::initWithContentRect_styleMask_backing_defer(
                mtm.alloc(),
                NSRect::new(NSPoint::ZERO, NSSize::new(800., 600.)),
                style,
                NSBackingStoreType::Buffered,
                false,
            );
            w.setReleasedWhenClosed(false);
            w
        };
        window.setTabbingMode(NSWindowTabbingMode::Disallowed);
        window.setMinSize(NSSize::new(360., 240.));
        window.setTitle(&NSString::from_str(title));
        restore(&window, saved.unwrap_or(frame));
        let content = window.contentView()?;
        view.removeFromSuperview();
        content.addSubview(&view);
        view.setFrame(content.bounds());
        view.setHidden(false);
        window.makeKeyAndOrderFront(None);
        Some(Self {
            id,
            window,
            parent,
            view,
            main_hidden: false,
            title: title.to_owned(),
        })
    }

    pub fn update_origin(&self, address: &str) {
        let origin = url::Url::parse(address)
            .ok()
            .filter(|url| matches!(url.scheme(), "http" | "https"))
            .map(|url| url.origin().ascii_serialization());
        let title = origin.map_or_else(
            || self.title.clone(),
            |origin| format!("{origin} — {}", self.title),
        );
        self.window.setTitle(&NSString::from_str(&title));
    }

    pub fn snapshot(&self) -> SavedTabWindow {
        SavedTabWindow {
            tab_id: self.id,
            frame: capture(&self.window),
        }
    }

    pub fn closed(&self) -> bool {
        !self.window.isVisible()
            && !self.window.isMiniaturized()
            && !self.view.isInFullScreenMode()
            && !MainThreadMarker::new()
                .is_some_and(|mtm| objc2_app_kit::NSApplication::sharedApplication(mtm).isHidden())
    }

    pub fn dock(self) {
        self.view.setHidden(true);
        self.view.removeFromSuperview();
        self.parent.addSubview(&self.view);
        if !self.closed() {
            self.window.close();
        }
        if self.main_hidden
            && let Some(main) = self.parent.window()
        {
            main.makeKeyAndOrderFront(None);
        }
    }
}
