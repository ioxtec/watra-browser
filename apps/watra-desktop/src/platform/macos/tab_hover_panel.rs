// A mouse-transparent child window keeps hover previews above native CEF views.
#![allow(unsafe_code)]

use objc2::{MainThreadMarker, rc::Retained};
use objc2_app_kit::{
    NSBackingStoreType, NSColor, NSFont, NSLineBreakMode, NSTextField, NSView, NSWindow,
    NSWindowOrderingMode, NSWindowStyleMask,
};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};

pub(crate) struct TabHoverPanel {
    parent: Retained<NSWindow>,
    panel: Retained<NSWindow>,
}

impl TabHoverPanel {
    pub(crate) fn show(parent: Retained<NSWindow>, lines: &[String]) -> Option<Self> {
        let mtm = MainThreadMarker::new()?;
        let visible = parent.screen()?.visibleFrame();
        let pointer = parent.mouseLocationOutsideOfEventStream();
        let pointer = parent
            .convertRectToScreen(NSRect::new(pointer, NSSize::ZERO))
            .origin;
        let width: f64 = 280.;
        let height = 14. + lines.len() as f64 * 19.;
        let left = pointer.x + 12.;
        let below = pointer.y - height - 12.;
        let bottom = if below < visible.origin.y {
            pointer.y + 16.
        } else {
            below
        };
        let left = left
            .min(visible.origin.x + visible.size.width - width)
            .max(visible.origin.x);
        let bottom = bottom
            .min(visible.origin.y + visible.size.height - height)
            .max(visible.origin.y);
        let frame = NSRect::new(NSPoint::new(left, bottom), NSSize::new(width, height));
        // SAFETY: The borderless window is allocated on AppKit's main thread. Rust owns it.
        let panel = unsafe {
            let panel = NSWindow::initWithContentRect_styleMask_backing_defer(
                mtm.alloc(),
                frame,
                NSWindowStyleMask::Borderless,
                NSBackingStoreType::Buffered,
                false,
            );
            panel.setReleasedWhenClosed(false);
            panel
        };
        let content = NSView::initWithFrame(mtm.alloc(), NSRect::new(NSPoint::ZERO, frame.size));
        for (index, line) in lines.iter().enumerate() {
            let line: String = line.chars().filter(|ch| !ch.is_control()).collect();
            let label = NSTextField::labelWithString(&NSString::from_str(&line), mtm);
            let (font, color) = if index == 0 {
                (NSFont::boldSystemFontOfSize(13.), NSColor::labelColor())
            } else {
                (
                    NSFont::systemFontOfSize(12.),
                    NSColor::secondaryLabelColor(),
                )
            };
            label.setFont(Some(&font));
            label.setTextColor(Some(&color));
            label.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
            label.setFrame(NSRect::new(
                NSPoint::new(10., height - 26. - index as f64 * 19.),
                NSSize::new(width - 20., 19.),
            ));
            content.addSubview(&label);
        }
        panel.setContentView(Some(&content));
        panel.setBackgroundColor(Some(&NSColor::windowBackgroundColor()));
        panel.setHasShadow(true);
        panel.setIgnoresMouseEvents(true);
        // SAFETY: This new window has no parent and cannot be an ancestor of the browser.
        unsafe { parent.addChildWindow_ordered(&panel, NSWindowOrderingMode::Above) };
        Some(Self { parent, panel })
    }
}

impl Drop for TabHoverPanel {
    fn drop(&mut self) {
        self.parent.removeChildWindow(&self.panel);
        self.panel.orderOut(None);
    }
}
