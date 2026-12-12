// Window dragging and resize cursors use public AppKit FFI APIs.
#![allow(unsafe_code)]

use crate::chrome_theme::ChromeTone;
use gpui::{App, Window, WindowBackgroundAppearance};
use std::cell::Cell;
thread_local! { static NATIVE_TRACKING: Cell<bool> = const { Cell::new(false) }; }
pub(crate) fn native_tracking_active() -> bool {
    NATIVE_TRACKING.with(Cell::get)
}

pub(super) fn with_native_tracking<T>(track: impl FnOnce() -> T) -> T {
    NATIVE_TRACKING.with(|state| {
        let previous = state.replace(true);
        let result = track();
        state.set(previous);
        result
    })
}

use objc2::{MainThreadMarker, rc::Retained};
use objc2_app_kit::{
    NSAppearance, NSAppearanceCustomization, NSAppearanceNameAqua, NSAppearanceNameDarkAqua,
    NSApplication, NSAutoresizingMaskOptions, NSView, NSVisualEffectBlendingMode,
    NSVisualEffectMaterial, NSVisualEffectState, NSVisualEffectView, NSWindow,
    NSWindowOrderingMode, NSWorkspace,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

#[derive(Default)]
pub(crate) struct ChromeBackdrop {
    effect: Option<Retained<NSVisualEffectView>>,
    tone: ChromeTone,
    translucent_menus: bool,
}

impl ChromeBackdrop {
    fn should_show(translucent: bool) -> bool {
        translucent
            && !NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceTransparency()
    }

    pub(crate) fn needs_refresh(&self, chrome: bool, menus: bool) -> bool {
        let allowed = Self::should_show(chrome || menus);
        (chrome && allowed) != self.effect.is_some() || (menus && allowed) != self.translucent_menus
    }

    pub(crate) fn menu_opacity(&self) -> f32 {
        if self.translucent_menus { 0.92 } else { 1. }
    }

    pub(crate) fn update(
        &mut self,
        window: &Window,
        chrome: bool,
        menus: bool,
        tone: ChromeTone,
    ) -> bool {
        let allowed = Self::should_show(chrome || menus);
        self.translucent_menus = menus && allowed;
        let enabled = chrome && allowed;
        if let Some(effect) = &self.effect
            && self.tone != tone
        {
            effect.setAppearance(native_appearance(tone).as_deref());
        }
        self.tone = tone;
        if enabled == self.effect.is_some() {
            return enabled;
        }

        if enabled {
            let Some(content) = native_window(window).and_then(|window| window.contentView())
            else {
                return false;
            };
            let mtm = MainThreadMarker::new().expect("Window chrome requires the main thread");
            let effect = NSVisualEffectView::initWithFrame(mtm.alloc(), content.bounds());
            effect.setAppearance(native_appearance(tone).as_deref());
            effect.setMaterial(NSVisualEffectMaterial::UnderWindowBackground);
            effect.setBlendingMode(NSVisualEffectBlendingMode::BehindWindow);
            effect.setState(NSVisualEffectState::FollowsWindowActiveState);
            effect.setAutoresizingMask(
                NSAutoresizingMaskOptions::ViewWidthSizable
                    | NSAutoresizingMaskOptions::ViewHeightSizable,
            );
            // Keep the material behind GPUI's view and all native browser controls.
            content.addSubview_positioned_relativeTo(&effect, NSWindowOrderingMode::Below, None);
            window.set_background_appearance(WindowBackgroundAppearance::Transparent);
            self.effect = Some(effect);
        } else if let Some(effect) = self.effect.take() {
            window.set_background_appearance(WindowBackgroundAppearance::Opaque);
            effect.removeFromSuperview();
        }

        enabled
    }
}

pub(super) fn native_appearance(tone: ChromeTone) -> Option<Retained<NSAppearance>> {
    let name = match tone {
        ChromeTone::Light => unsafe { NSAppearanceNameAqua },
        ChromeTone::Dark => unsafe { NSAppearanceNameDarkAqua },
    };
    NSAppearance::appearanceNamed(name)
}

pub(super) fn native_window(window: &Window) -> Option<Retained<NSWindow>> {
    let handle = HasWindowHandle::window_handle(window).ok()?;
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        return None;
    };
    let view = unsafe { &*handle.ns_view.as_ptr().cast::<NSView>() };
    view.window()
}

pub(super) fn front_native_window() -> Option<Retained<NSWindow>> {
    let app = NSApplication::sharedApplication(MainThreadMarker::new()?);
    app.keyWindow().or_else(|| {
        app.orderedWindows()
            .iter()
            .find(|window| window.isVisible())
    })
}

pub(crate) fn begin_drag(window: &Window, cx: &mut App) {
    let Some(native_window) = native_window(window) else {
        return;
    };
    let mtm = MainThreadMarker::new().expect("Window dragging requires the main thread");
    let Some(event) = NSApplication::sharedApplication(mtm).currentEvent() else {
        return;
    };
    // AppKit runs a nested tracking loop; enter it after GPUI has released its context.
    cx.spawn(async move |_| {
        with_native_tracking(|| native_window.performWindowDragWithEvent(&event));
    })
    .detach();
}

pub(crate) fn resize_position(
    x: f64,
    y: f64,
    width: f64,
    height: f64,
) -> Option<objc2_app_kit::NSCursorFrameResizePosition> {
    use objc2_app_kit::NSCursorFrameResizePosition as Position;
    if !(-6. ..=width + 6.).contains(&x)
        || !(-6. ..=height + 6.).contains(&y)
        || (x > 6. && x < width - 6. && y > 6. && y < height - 6.)
    {
        return None;
    }
    Some(
        match (x <= 12., x >= width - 12., y <= 12., y >= height - 12.) {
            (true, _, true, _) => Position::BottomLeft,
            (true, _, _, true) => Position::TopLeft,
            (_, true, true, _) => Position::BottomRight,
            (_, true, _, true) => Position::TopRight,
            (true, _, _, _) => Position::Left,
            (_, true, _, _) => Position::Right,
            (_, _, true, _) => Position::Bottom,
            _ => Position::Top,
        },
    )
}

#[allow(deprecated)]
pub(crate) fn set_resize_cursor(position: objc2_app_kit::NSCursorFrameResizePosition) {
    use objc2::{ClassType, msg_send, sel};
    use objc2_app_kit::{
        NSCursor, NSCursorFrameResizeDirections, NSCursorFrameResizePosition as Position,
    };
    let modern: bool = unsafe {
        msg_send![NSCursor::class(), respondsToSelector: sel!(frameResizeCursorFromPosition:inDirections:)]
    };
    let cursor = if modern {
        NSCursor::frameResizeCursorFromPosition_inDirections(
            position,
            NSCursorFrameResizeDirections::All,
        )
    } else {
        // Older macOS releases have only the basic public resize cursors.
        match position {
            Position::Left | Position::Right => NSCursor::resizeLeftRightCursor(),
            Position::Top | Position::Bottom => NSCursor::resizeUpDownCursor(),
            _ => NSCursor::crosshairCursor(),
        }
    };
    cursor.set();
}

#[cfg(test)]
mod tests {
    use super::resize_position;
    use objc2_app_kit::NSCursorFrameResizePosition as Position;
    #[test]
    fn maps_each_edge_and_corner_to_its_native_cursor() {
        for (x, y, expected) in [
            (1., 300., Position::Left),
            (899., 300., Position::Right),
            (450., 599., Position::Top),
            (450., 1., Position::Bottom),
            (1., 1., Position::BottomLeft),
            (899., 1., Position::BottomRight),
            (1., 599., Position::TopLeft),
            (899., 599., Position::TopRight),
        ] {
            assert_eq!(resize_position(x, y, 900., 600.), Some(expected));
        }
        assert_eq!(resize_position(200., 300., 900., 600.), None);
    }
}
