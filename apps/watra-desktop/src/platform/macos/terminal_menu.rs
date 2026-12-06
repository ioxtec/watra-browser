#![allow(unsafe_code)]

use super::window_chrome::{native_window, track_native};
use crate::{
    address_layout::{BAR_TOP, CONTROL_SIZE},
    renderer_host::TerminalPresentation,
};
use gpui::{App, AsyncApp, Window};
use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, rc::Retained, sel,
};
use objc2_app_kit::{NSControlStateValueOn, NSMenu, NSMenuItem};
use objc2_foundation::{NSObject, NSObjectProtocol, NSPoint, NSString};
use std::cell::Cell;

define_class! {
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Cell<Option<usize>>]
    struct MenuTarget;

    unsafe impl NSObjectProtocol for MenuTarget {}

    impl MenuTarget {
        #[unsafe(method(selectTerminalPresentation:))]
        fn select(&self, item: &NSMenuItem) {
            self.ivars().set(usize::try_from(item.tag()).ok());
        }
    }
}

pub(crate) fn show(
    window: &Window,
    cx: &mut App,
    left: f32,
    current: Option<TerminalPresentation>,
    choices: [(TerminalPresentation, String); 3],
    on_select: impl FnOnce(TerminalPresentation, &mut AsyncApp) + 'static,
) {
    let Some(view) = native_window(window).and_then(|window| window.contentView()) else {
        return;
    };
    cx.spawn(async move |cx| {
        let mtm = MainThreadMarker::new().expect("The terminal menu requires the main thread");
        let target = MenuTarget::alloc(mtm).set_ivars(Cell::new(None));
        let target: Retained<MenuTarget> = unsafe { msg_send![super(target), init] };
        let menu = NSMenu::new(mtm);
        menu.setAutoenablesItems(false);
        for (index, (mode, label)) in choices.iter().enumerate() {
            let item = NSMenuItem::new(mtm);
            item.setTitle(&NSString::from_str(label));
            // The target stays alive throughout AppKit's synchronous menu tracking.
            unsafe {
                item.setTarget(Some(&target));
                item.setAction(Some(sel!(selectTerminalPresentation:)));
            }
            item.setTag(index as isize);
            item.setEnabled(current.is_some());
            if current == Some(*mode) {
                item.setState(NSControlStateValueOn);
            }
            menu.addItem(&item);
        }
        let bounds = view.bounds();
        let top = f64::from(BAR_TOP + CONTROL_SIZE);
        let y = if view.isFlipped() {
            top
        } else {
            bounds.size.height - top
        };
        let anchor = NSPoint::new(bounds.origin.x + f64::from(left), bounds.origin.y + y);
        // Release GPUI's context before AppKit enters its nested event loop.
        track_native(|| menu.popUpMenuPositioningItem_atLocation_inView(None, anchor, Some(&view)));
        if let Some((mode, _)) = target.ivars().get().and_then(|index| choices.get(index)) {
            on_select(*mode, cx);
        }
    })
    .detach();
}
