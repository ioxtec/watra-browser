//! Keeps native menu tracking outside the GPUI update and above the CEF view.
#![allow(unsafe_code)]

use super::window_chrome::{native_window, with_native_tracking};
use gpui::{App, Pixels, Point, Window};
use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, rc::Retained, sel,
};
use objc2_app_kit::{NSControlStateValueOn, NSMenu, NSMenuItem};
use objc2_foundation::{NSObject, NSObjectProtocol, NSPoint, NSString};
use std::cell::Cell;

pub(crate) enum Entry<T> {
    Action {
        title: String,
        checked: bool,
        action: T,
    },
    Disabled {
        title: String,
    },
    Submenu {
        title: String,
        entries: Vec<Entry<T>>,
    },
}

define_class! {
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Cell<Option<usize>>]
    struct WatraContextMenuTarget;

    unsafe impl NSObjectProtocol for WatraContextMenuTarget {}

    impl WatraContextMenuTarget {
        #[unsafe(method(selectMenuItem:))]
        fn select_item(&self, item: &NSMenuItem) {
            self.ivars().set(usize::try_from(item.tag()).ok());
        }
    }
}

pub(crate) fn show<T: 'static>(
    window: &Window,
    position: Point<Pixels>,
    entries: Vec<Entry<T>>,
    cx: &mut App,
    on_select: impl FnOnce(T) + 'static,
) {
    let Some(parent) = native_window(window) else {
        return;
    };
    cx.foreground_executor()
        .spawn(async move {
            if !parent.isVisible() || parent.attachedSheet().is_some() {
                return;
            }
            let Some(view) = parent.contentView() else {
                return;
            };
            let mtm = parent.mtm();
            let target = WatraContextMenuTarget::alloc(mtm).set_ivars(Cell::new(None));
            // SAFETY: target has initialized Rust ivars and is created on the main thread.
            let target: Retained<WatraContextMenuTarget> =
                unsafe { msg_send![super(target), init] };
            let mut actions = Vec::new();
            let menu = build_menu("", entries, &target, &mut actions, mtm);
            let bounds = view.bounds();
            let y = f64::from(f32::from(position.y));
            let anchor = NSPoint::new(
                bounds.origin.x + f64::from(f32::from(position.x)),
                bounds.origin.y
                    + if view.isFlipped() {
                        y
                    } else {
                        bounds.size.height - y
                    },
            );
            with_native_tracking(|| {
                menu.popUpMenuPositioningItem_atLocation_inView(None, anchor, Some(&view))
            });
            if let Some(action) = target
                .ivars()
                .get()
                .and_then(|index| actions.into_iter().nth(index))
            {
                on_select(action);
            }
        })
        .detach();
}

fn build_menu<T>(
    title: &str,
    entries: Vec<Entry<T>>,
    target: &WatraContextMenuTarget,
    actions: &mut Vec<T>,
    mtm: MainThreadMarker,
) -> Retained<NSMenu> {
    let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(title));
    menu.setAutoenablesItems(false);
    for entry in entries {
        let item = NSMenuItem::new(mtm);
        match entry {
            Entry::Action {
                title,
                checked,
                action,
            } => {
                item.setTitle(&NSString::from_str(&title));
                item.setTag(actions.len() as isize);
                actions.push(action);
                // SAFETY: target stays alive during menu tracking and implements this selector.
                unsafe {
                    item.setTarget(Some(target));
                    item.setAction(Some(sel!(selectMenuItem:)));
                }
                if checked {
                    item.setState(NSControlStateValueOn);
                }
            }
            Entry::Disabled { title } => {
                item.setTitle(&NSString::from_str(&title));
                item.setEnabled(false);
            }
            Entry::Submenu { title, entries } => {
                item.setTitle(&NSString::from_str(&title));
                item.setSubmenu(Some(&build_menu(&title, entries, target, actions, mtm)));
            }
        }
        menu.addItem(&item);
    }
    menu
}
