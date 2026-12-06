use super::window_chrome::native_window;
use block2::RcBlock;
use gpui::Window;
use objc2::MainThreadMarker;
use objc2_app_kit::{NSAccessibility, NSAlert, NSAlertFirstButtonReturn, NSTextField};
use objc2_foundation::{NSSize, NSString};

pub(crate) fn show(
    window: &Window,
    title: &str,
    value: &str,
    detail: Option<&str>,
    save: &str,
    cancel: &str,
    on_save: impl Fn(String) + 'static,
) {
    let Some(parent) = native_window(window) else {
        return;
    };
    if parent.attachedSheet().is_some() {
        return;
    }
    let mtm = MainThreadMarker::new().expect("A text prompt requires the main thread");
    let title = NSString::from_str(title);
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&title);
    if let Some(detail) = detail {
        alert.setInformativeText(&NSString::from_str(detail));
    }
    alert.addButtonWithTitle(&NSString::from_str(save));
    alert
        .addButtonWithTitle(&NSString::from_str(cancel))
        .setKeyEquivalent(&NSString::from_str("\u{1b}"));
    let field = NSTextField::textFieldWithString(&NSString::from_str(value), mtm);
    field.setFrameSize(NSSize::new(240., 24.));
    field.setAccessibilityLabel(Some(&title));
    alert.setAccessoryView(Some(&field));
    alert.layout();
    alert.window().setInitialFirstResponder(Some(&field));

    let completion = RcBlock::new(move |response| {
        if response == NSAlertFirstButtonReturn {
            on_save(field.stringValue().to_string());
        }
    });
    alert.beginSheetModalForWindow_completionHandler(&parent, Some(&completion));
}
