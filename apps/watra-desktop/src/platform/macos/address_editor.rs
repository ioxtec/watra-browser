// AppKit owns text editing and draws the address panel above the embedded CEF view.
#![allow(unsafe_code)]

use super::native_overlay::NativeOverlayHost;
use crate::{
    address_input::{Destination, navigation_target},
    address_layout::{
        ADDRESS_FONT_SIZE, ADDRESS_ICON_INSET, ADDRESS_RESULT_STEP, ADDRESS_TEXT_INSET, BAR_HEIGHT,
        ChromeLayout,
    },
    address_suggestions::{
        AddressAction, AddressCandidate, AddressSuggestions, CandidateSource, MAX_ADDRESS_MATCHES,
        TabTarget,
    },
    diagnostics,
    motion::Transition,
    renderer_host::RendererLayout,
};
use block2::RcBlock;
use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::Retained,
    runtime::{AnyObject, NSObject, ProtocolObject, Sel},
    sel,
};
use objc2_app_kit::{
    NSAppearanceCustomization, NSBox, NSBoxType, NSButton, NSCellImagePosition, NSColor, NSControl,
    NSControlTextEditingDelegate, NSEvent, NSEventMask, NSEventModifierFlags, NSFocusRingType,
    NSFont, NSImage, NSImageView, NSLineBreakMode, NSTextAlignment, NSTextField,
    NSTextFieldDelegate, NSTextInputClient, NSTextView, NSTitlePosition, NSView, NSWorkspace,
};
use objc2_foundation::{
    NSNotification, NSObjectProtocol, NSPoint, NSRange, NSRect, NSSize, NSString,
};
use std::{
    cell::{Cell, RefCell},
    ffi::c_void,
    ptr::NonNull,
    rc::Rc,
};

pub(crate) fn reduce_motion() -> bool {
    NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()
}

struct AddressState {
    editing: Rc<Cell<bool>>,
    pending_action: Rc<RefCell<Option<AddressAction>>>,
    suggestions: RefCell<AddressSuggestions>,
    submit_requested: Cell<bool>,
    results_dirty: Cell<bool>,
}

define_class! {
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = AddressState]
    struct AddressTarget;

    unsafe impl NSObjectProtocol for AddressTarget {}
    unsafe impl NSTextFieldDelegate for AddressTarget {}
    #[allow(non_snake_case)]
    unsafe impl NSControlTextEditingDelegate for AddressTarget {
        #[unsafe(method(controlTextDidChange:))]
        fn controlTextDidChange(&self, _: &NSNotification) {
            self.ivars().results_dirty.set(true);
        }

        #[unsafe(method(controlTextDidEndEditing:))]
        fn controlTextDidEndEditing(&self, _: &NSNotification) {
            self.ivars().editing.set(false);
        }

        #[unsafe(method(control:textView:doCommandBySelector:))]
        unsafe fn control_textView_doCommandBySelector(
            &self,
            _: &NSControl,
            editor: &NSTextView,
            command: Sel,
        ) -> bool {
            if editor.hasMarkedText() {
                false
            } else if command == sel!(cancelOperation:) {
                let state = self.ivars();
                if editor.string().length() == 0 && !state.suggestions.borrow().tabs_only {
                    state
                        .pending_action
                        .borrow_mut()
                        .get_or_insert(AddressAction::CancelEmpty);
                }
                self.ivars().editing.set(false);
                true
            } else if command == sel!(insertNewline:) {
                self.update_query(&editor.string().to_string());
                let selected = self.ivars().suggestions.borrow().selected;
                self.submit_row(selected);
                true
            } else if command == sel!(moveUp:) || command == sel!(moveDown:) {
                let direction = if command == sel!(moveUp:) { -1 } else { 1 };
                self.move_selection(editor, direction);
                true
            } else {
                false
            }
        }
    }

    impl AddressTarget {
        #[unsafe(method(submitSuggestion:))]
        fn submit_suggestion(&self, _: &NSButton) {
            self.ivars().submit_requested.set(true);
        }

        #[unsafe(method(submitResult:))]
        fn submit_result(&self, button: &NSButton) {
            if let Ok(row) = usize::try_from(button.tag()) {
                self.submit_row(row);
            }
        }

        #[unsafe(method(dismissAddress:))]
        fn dismiss(&self, _: &NSButton) {
            self.ivars().editing.set(false);
        }
    }
}

impl AddressTarget {
    fn handle_navigation_key(&self, key: &NSEvent, editor: &NSTextView) -> bool {
        let modifiers = key.modifierFlags()
            & (NSEventModifierFlags::Shift
                | NSEventModifierFlags::Control
                | NSEventModifierFlags::Option
                | NSEventModifierFlags::Command);
        if modifiers == NSEventModifierFlags::Control
            && matches!(key.keyCode(), 36 | 76)
            && !self.ivars().suggestions.borrow().tabs_only
        {
            self.update_query(&editor.string().to_string());
            let row = self.ivars().suggestions.borrow().first_open_tab_row();
            if let Some(row) = row {
                self.submit_row(row);
            }
            return true;
        }
        if !modifiers.is_empty() {
            return false;
        }
        let direction = match key.keyCode() {
            125 => Some(1),
            126 => Some(-1),
            _ => match key
                .characters()
                .as_deref()
                .map(NSString::to_string)
                .as_deref()
            {
                Some("\u{f701}" | "\u{1f}") => Some(1),
                Some("\u{f700}" | "\u{1e}") => Some(-1),
                _ => None,
            },
        };
        if let Some(direction) = direction {
            self.move_selection(editor, direction);
        }
        direction.is_some()
    }

    fn move_selection(&self, editor: &NSTextView, direction: isize) {
        self.update_query(&editor.string().to_string());
        if self
            .ivars()
            .suggestions
            .borrow_mut()
            .move_selection(direction)
        {
            self.ivars().results_dirty.set(true);
        }
    }

    fn update_query(&self, query: &str) {
        if self.ivars().suggestions.borrow_mut().set_query(query) {
            self.ivars().results_dirty.set(true);
        }
    }

    fn submit_row(&self, row: usize) {
        if self.ivars().editing.get()
            && let Some(action) = self.ivars().suggestions.borrow().action(row)
        {
            self.ivars().pending_action.replace(Some(action));
            self.ivars().editing.set(false);
            diagnostics::event("address.submit");
        }
    }
}

define_class! {
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Rc<Cell<bool>>]
    struct AddressPanel;

    impl AddressPanel {
        #[unsafe(method_id(hitTest:))]
        fn hit_test(&self, point: NSPoint) -> Option<Retained<NSView>> {
            // Let the underlying page receive input during the closing animation.
            if !self.ivars().get() {
                None
            } else {
                unsafe { msg_send![super(self), hitTest: point] }
            }
        }
    }
}

#[derive(Clone)]
pub(crate) struct AddressLabels {
    pub(crate) placeholder: String,
    pub(crate) engine: crate::address_input::SearchEngine,
    pub(crate) search: String,
    pub(crate) open: String,
    pub(crate) dismiss: String,
    pub(crate) switch_tab: String,
    pub(crate) reopen_tab: String,
    pub(crate) history_result: String,
    pub(crate) tab_search: String,
    pub(crate) no_tabs: String,
}

struct AddressResultRow {
    background: Retained<NSBox>,
    button: Retained<NSButton>,
    hint: Retained<NSTextField>,
}

/// Handle navigation keys before AppKit inserts their control characters into the field.
struct AddressKeyMonitor(Option<Retained<AnyObject>>);

impl AddressKeyMonitor {
    fn new(field: Retained<NSTextField>, target: Retained<AddressTarget>) -> Self {
        let block = RcBlock::new(move |event: NonNull<NSEvent>| {
            let key = unsafe { event.as_ref() };
            if target.ivars().editing.get()
                && field.window().is_some_and(|window| window.isKeyWindow())
                && let Some(editor) = field
                    .currentEditor()
                    .and_then(|editor| editor.downcast::<NSTextView>().ok())
                && !editor.hasMarkedText()
                && target.handle_navigation_key(key, &editor)
            {
                return std::ptr::null_mut();
            }
            event.as_ptr()
        });
        Self(unsafe {
            NSEvent::addLocalMonitorForEventsMatchingMask_handler(NSEventMask::KeyDown, &block)
        })
    }
}

impl Drop for AddressKeyMonitor {
    fn drop(&mut self) {
        if let Some(monitor) = &self.0 {
            unsafe { NSEvent::removeMonitor(monitor) };
        }
    }
}

pub(crate) struct AddressEditor {
    _key_monitor: AddressKeyMonitor,
    field: Retained<NSTextField>,
    panel: Retained<AddressPanel>,
    background: Retained<NSBox>,
    glyph: Retained<NSImageView>,
    suggestion_background: Retained<NSBox>,
    suggestion: Retained<NSButton>,
    return_key: Retained<NSTextField>,
    result_rows: Vec<AddressResultRow>,
    dismiss: Retained<NSButton>,
    overlay_host: NativeOverlayHost,
    target: Retained<AddressTarget>,
    layout: Cell<RendererLayout>,
    current_url: RefCell<String>,
    was_open: Cell<bool>,
    motion: RefCell<Transition>,
    search_image: Option<Retained<NSImage>>,
    open_image: Option<Retained<NSImage>>,
    tab_image: Option<Retained<NSImage>>,
    history_image: Option<Retained<NSImage>>,
    labels: AddressLabels,
}

impl AddressEditor {
    pub(crate) unsafe fn new(
        parent: *mut c_void,
        pending_action: Rc<RefCell<Option<AddressAction>>>,
        editing: Rc<Cell<bool>>,
        labels: AddressLabels,
        layout: RendererLayout,
    ) -> Self {
        let mtm = MainThreadMarker::new().expect("Address editor requires the main thread");
        let mut overlay_host = unsafe { NativeOverlayHost::new(parent) };
        let panel = AddressPanel::alloc(mtm).set_ivars(editing.clone());
        let panel: Retained<AddressPanel> =
            unsafe { msg_send![super(panel), initWithFrame: NSRect::default()] };
        panel.setWantsLayer(true);
        panel.setHidden(true);
        if let Some(layer) = panel.layer() {
            unsafe {
                let _: () = msg_send![&*layer, setShadowOpacity: 0.48_f32];
                let _: () = msg_send![&*layer, setShadowRadius: 15.0_f64];
                let _: () = msg_send![&*layer, setShadowOffset: NSSize::new(0., -6.)];
            }
        }

        let background = box_view(mtm, 13.);
        background.setBorderWidth(1.);
        panel.addSubview(&background);

        let target = AddressTarget::alloc(mtm).set_ivars(AddressState {
            editing,
            pending_action,
            suggestions: RefCell::new(AddressSuggestions::new(labels.engine)),
            submit_requested: Cell::new(false),
            results_dirty: Cell::new(true),
        });
        let target: Retained<AddressTarget> = unsafe { msg_send![super(target), init] };

        let field = NSTextField::textFieldWithString(&NSString::from_str(""), mtm);
        field.setPlaceholderString(Some(&NSString::from_str(&labels.placeholder)));
        field.setBezeled(false);
        field.setBordered(false);
        field.setFocusRingType(NSFocusRingType::None);
        field.setDrawsBackground(false);
        field.setUsesSingleLineMode(true);
        field.setFont(Some(&NSFont::systemFontOfSize(f64::from(
            ADDRESS_FONT_SIZE,
        ))));
        unsafe { field.setDelegate(Some(ProtocolObject::from_ref(&*target))) };

        let search_image = symbol("magnifyingglass");
        let open_image = symbol("arrow.up.right");
        let glyph = NSImageView::initWithFrame(NSImageView::alloc(mtm), NSRect::default());
        glyph.setImage(search_image.as_deref());
        panel.addSubview(&glyph);

        let dismiss = button(mtm, "esc", &target, sel!(dismissAddress:));
        dismiss.setFont(Some(&NSFont::monospacedSystemFontOfSize_weight(10., 0.)));
        dismiss.setToolTip(Some(&NSString::from_str(&labels.dismiss)));
        panel.addSubview(&dismiss);
        panel.addSubview(&field);

        let suggestion_background = box_view(mtm, 8.);
        panel.addSubview(&suggestion_background);

        let suggestion = button(mtm, &labels.search, &target, sel!(submitSuggestion:));
        suggestion.setAlignment(NSTextAlignment::Left);
        suggestion.setFont(Some(&NSFont::systemFontOfSize(13.)));
        suggestion.setImagePosition(NSCellImagePosition::ImageLeft);
        suggestion.setImage(search_image.as_deref());
        panel.addSubview(&suggestion);

        let return_key = NSTextField::labelWithString(&NSString::from_str("↵"), mtm);
        return_key.setFont(Some(&NSFont::systemFontOfSize(15.)));
        panel.addSubview(&return_key);

        let tab_image = symbol("rectangle.on.rectangle");
        let history_image = symbol("clock");
        let result_rows = (1..=MAX_ADDRESS_MATCHES)
            .map(|index| {
                let background = box_view(mtm, 8.);
                panel.addSubview(&background);
                let button = button(mtm, "", &target, sel!(submitResult:));
                button.setTag(index as isize);
                button.setAlignment(NSTextAlignment::Left);
                button.setFont(Some(&NSFont::systemFontOfSize(13.)));
                button.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
                button.setImagePosition(NSCellImagePosition::ImageLeft);
                panel.addSubview(&button);
                let hint =
                    NSTextField::labelWithString(&NSString::from_str(&labels.switch_tab), mtm);
                hint.setAlignment(NSTextAlignment::Right);
                hint.setFont(Some(&NSFont::systemFontOfSize(11.)));
                panel.addSubview(&hint);
                AddressResultRow {
                    background,
                    button,
                    hint,
                }
            })
            .collect();

        overlay_host.add_layer(&panel);
        let editor = Self {
            _key_monitor: AddressKeyMonitor::new(field.clone(), target.clone()),
            field,
            panel,
            background,
            glyph,
            suggestion_background,
            suggestion,
            return_key,
            result_rows,
            dismiss,
            overlay_host,
            target,
            layout: Cell::new(layout),
            current_url: RefCell::new(String::new()),
            was_open: Cell::new(false),
            motion: RefCell::new(Transition::new(0.)),
            search_image,
            open_image,
            tab_image,
            history_image,
            labels,
        };
        editor.update_appearance();
        editor
    }

    fn update_appearance(&self) {
        let tone = self.layout.get().chrome_tone;
        let palette = tone.palette();
        self.panel
            .setAppearance(super::window_chrome::native_appearance(tone).as_deref());
        self.background.setFillColor(&color(palette.panel, 1.));
        self.background
            .setBorderColor(&color(palette.overlay, 0.13));
        self.field.setTextColor(Some(&color(palette.text, 1.)));
        let muted = color(palette.muted, 1.);
        self.glyph.setContentTintColor(Some(&muted));
        self.return_key.setTextColor(Some(&muted));
        for row in &self.result_rows {
            row.hint.setTextColor(Some(&muted));
        }
        self.update_results();
    }

    pub(crate) fn update_layout(&self, layout: RendererLayout) -> bool {
        if self.layout.replace(layout).chrome_tone != layout.chrome_tone {
            self.update_appearance();
        }
        self.update_frame()
    }

    pub(crate) fn raise(&self) {
        self.overlay_host.raise_layers();
    }

    pub(crate) fn update_frame(&self) -> bool {
        let state = self.target.ivars();
        if state.submit_requested.replace(false) {
            self.target.update_query(&self.query());
            self.target.submit_row(0);
        }
        let open = state.editing.get();
        let changed = self.was_open.replace(open) != open;
        let mut restore_page_focus = false;
        if changed {
            let duration = if reduce_motion() {
                0
            } else if open {
                180
            } else {
                110
            };
            self.motion
                .borrow_mut()
                .animate_to(f32::from(open), duration);
            if open {
                self.raise();
                diagnostics::event("address.native_field.visible");
            } else {
                diagnostics::event("address.native_field.hidden");
                if let Some(window) = self.field.window()
                    && self.field.currentEditor().is_some()
                {
                    window.makeFirstResponder(None);
                    restore_page_focus = window.isKeyWindow();
                }
            }
        }
        let progress = self.motion.borrow().value();
        if !open && progress == 0. {
            if !self.panel.isHidden() {
                self.panel.setHidden(true);
            }
            return restore_page_focus;
        }
        let Some(parent) = (unsafe { self.panel.superview() }) else {
            return restore_page_focus;
        };
        let bounds = parent.bounds();
        let renderer_layout = self.layout.get();
        let layout = ChromeLayout::new(
            bounds.size.width as f32,
            renderer_layout.sidebar_width,
            renderer_layout.show_space_switcher,
            renderer_layout.toolbar_layout,
        );
        if open && state.results_dirty.replace(false) {
            self.target.update_query(&self.query());
            self.update_results();
            state.results_dirty.set(false);
        }
        let results = state.suggestions.borrow();
        let editor = layout.editor(progress, results.extra_rows());
        let width = f64::from(editor.horizontal.width);
        let height = f64::from(editor.height);
        let top = f64::from(editor.top);
        let y = if parent.isFlipped() {
            top
        } else {
            bounds.size.height - top - height
        };
        set_frame(
            &self.panel,
            bounds.origin.x + f64::from(editor.horizontal.left),
            bounds.origin.y + y,
            width,
            height,
        );

        set_frame(&self.background, 0., 0., width, height);
        let row_y = height - 89.;
        let bar_offset = f64::from(layout.bar.left - editor.horizontal.left);
        let text_left = bar_offset + f64::from(ADDRESS_TEXT_INSET);
        let bar_center = height - f64::from(BAR_HEIGHT) / 2.;
        set_frame(
            &self.glyph,
            bar_offset + f64::from(ADDRESS_ICON_INSET),
            bar_center - 8.,
            16.,
            16.,
        );
        // NSTextField adds two points of text inset inside its frame.
        set_frame(
            &self.field,
            text_left - 2.,
            bar_center - 9.,
            (width - text_left - 45.).max(1.),
            18.,
        );
        set_frame(&self.dismiss, width - 44., bar_center - 11.5, 34., 23.);
        set_frame(&self.suggestion_background, 8., row_y, width - 16., 35.);
        set_frame(&self.suggestion, 20., row_y, width - 45., 35.);
        set_frame(&self.return_key, width - 34., row_y + 8., 18., 20.);
        self.panel.setAlphaValue(if open {
            0.82 + f64::from(progress) * 0.18
        } else {
            f64::from(progress)
        });
        for view in [&*self.field as &NSView, &*self.glyph, &*self.dismiss] {
            view.setAlphaValue(if open { 1. } else { 0. });
        }
        let show_main_row = !results.tabs_only || results.result_count() == 0;
        let row_visibility = |y: f64| ((y - 2.) / 9.).clamp(0., 1.);
        for view in [&*self.suggestion_background as &NSView, &*self.suggestion] {
            view.setAlphaValue(row_visibility(row_y));
            view.setHidden(!show_main_row || row_y <= 2.);
        }
        self.return_key.setAlphaValue(row_visibility(row_y));
        self.return_key
            .setHidden(results.selected != 0 || !self.suggestion.isEnabled() || row_y <= 2.);
        for (index, row) in self.result_rows.iter().enumerate() {
            let offset = index + usize::from(show_main_row);
            let y = row_y - offset as f64 * f64::from(ADDRESS_RESULT_STEP);
            set_frame(&row.background, 8., y, width - 16., 35.);
            set_frame(&row.button, 20., y, width - 147., 35.);
            set_frame(&row.hint, width - 122., y + 9., 104., 18.);
            for view in [&*row.background as &NSView, &*row.button, &*row.hint] {
                view.setAlphaValue(row_visibility(y));
                view.setHidden(index >= results.result_count() || y <= 2.);
            }
        }
        if self.panel.isHidden() {
            self.panel.setHidden(false);
        }
        restore_page_focus
    }

    pub(crate) fn extra_rows(&self) -> usize {
        self.target.ivars().suggestions.borrow().extra_rows()
    }

    pub(crate) fn set_url(&self, url: &str) {
        self.current_url.replace(url.to_owned());
    }

    fn query(&self) -> String {
        self.field.currentEditor().map_or_else(
            || self.field.stringValue().to_string(),
            |editor| editor.string().to_string(),
        )
    }

    pub(crate) fn set_search_engine(&self, engine: crate::address_input::SearchEngine) {
        self.target.ivars().suggestions.borrow_mut().engine = engine;
        self.update_results();
    }

    fn update_results(&self) {
        let results = self.target.ivars().suggestions.borrow();
        let overlay = self.layout.get().chrome_tone.palette().overlay;
        let kind = (!results.tabs_only)
            .then(|| navigation_target(&self.query(), results.engine))
            .flatten()
            .map(|target| matches!(target, Destination::Location(_)));
        let search = format!("{} {}", self.labels.search, results.engine.name());
        let (label, image) = if results.tabs_only {
            (&self.labels.no_tabs, None)
        } else if kind == Some(true) {
            (&self.labels.open, self.open_image.as_deref())
        } else {
            (&search, self.search_image.as_deref())
        };
        self.suggestion.setTitle(&NSString::from_str(label));
        self.suggestion.setImage(image);
        self.suggestion.setEnabled(kind.is_some());
        self.suggestion_background.setFillColor(&result_color(
            overlay,
            kind.is_some() && results.selected == 0,
        ));
        let quick_switch_row = results.first_open_tab_row();
        for (index, row) in self.result_rows.iter().enumerate() {
            let row_index = index + 1;
            if let Some(candidate) = results.candidate_at_row(row_index) {
                let label = NSString::from_str(&candidate.label());
                row.button.setTitle(&label);
                row.button.setToolTip(Some(&label));
                let selected = results.selected == row_index;
                let (action, image) = match &candidate.source {
                    CandidateSource::Tab(TabTarget::Open(_)) => {
                        (&self.labels.switch_tab, self.tab_image.as_deref())
                    }
                    CandidateSource::Tab(TabTarget::Closed(_)) => {
                        (&self.labels.reopen_tab, self.tab_image.as_deref())
                    }
                    CandidateSource::Visit => {
                        (&self.labels.history_result, self.history_image.as_deref())
                    }
                };
                row.button.setImage(image);
                let hint = if selected {
                    format!("{action} ↵")
                } else if quick_switch_row == Some(row_index) {
                    format!("{action} ⌃↵")
                } else {
                    action.clone()
                };
                row.hint.setStringValue(&NSString::from_str(&hint));
                row.background
                    .setFillColor(&result_color(overlay, selected));
            }
        }
    }

    pub(crate) fn refresh_candidates(&self, candidates: Vec<AddressCandidate>, tabs_only: bool) {
        let state = self.target.ivars();
        state
            .suggestions
            .borrow_mut()
            .reset(candidates, &self.query(), tabs_only);
        state.results_dirty.set(true);
        self.update_frame();
    }

    pub(crate) fn focus(&self, candidates: Vec<AddressCandidate>, tabs_only: bool) {
        let state = self.target.ivars();
        if !state.editing.get() {
            return;
        }
        self.field
            .setPlaceholderString(Some(&NSString::from_str(if tabs_only {
                &self.labels.tab_search
            } else {
                &self.labels.placeholder
            })));
        let mode_changed = state.suggestions.borrow().tabs_only != tabs_only;
        if self.field.currentEditor().is_none() || mode_changed || tabs_only {
            let value = if tabs_only {
                NSString::from_str("")
            } else {
                NSString::from_str(&self.current_url.borrow())
            };
            if let Some(editor) = self.field.currentEditor() {
                editor.setString(&value);
            } else {
                self.field.setStringValue(&value);
            }
        }
        self.refresh_candidates(candidates, tabs_only);
        let Some(window) = self.field.window() else {
            return;
        };
        if window.makeFirstResponder(Some(&self.field)) {
            if let Some(editor) = self.field.currentEditor() {
                editor.setSelectedRange(NSRange::new(0, editor.string().length()));
            }
            diagnostics::event("address.focus.first_responder_set");
        } else {
            self.target.ivars().editing.set(false);
            diagnostics::event("address.focus.first_responder_rejected");
        }
    }
}

fn result_color(overlay: u32, selected: bool) -> Retained<NSColor> {
    color(overlay, if selected { 0.15 } else { 0.035 })
}

fn color(rgb: u32, alpha: f64) -> Retained<NSColor> {
    let channel = |shift: u32| f64::from((rgb >> shift) & 0xff) / 255.;
    NSColor::colorWithSRGBRed_green_blue_alpha(channel(16), channel(8), channel(0), alpha)
}

fn box_view(mtm: MainThreadMarker, radius: f64) -> Retained<NSBox> {
    let view = NSBox::initWithFrame(NSBox::alloc(mtm), NSRect::default());
    view.setBoxType(NSBoxType::Custom);
    view.setTitlePosition(NSTitlePosition::NoTitle);
    view.setTransparent(false);
    view.setBorderWidth(0.);
    view.setCornerRadius(radius);
    view
}

fn button(
    mtm: MainThreadMarker,
    title: &str,
    target: &AddressTarget,
    action: Sel,
) -> Retained<NSButton> {
    let button = unsafe {
        NSButton::buttonWithTitle_target_action(
            &NSString::from_str(title),
            Some(target),
            Some(action),
            mtm,
        )
    };
    button.setBordered(false);
    button.setRefusesFirstResponder(true);
    button
}

fn symbol(name: &str) -> Option<Retained<NSImage>> {
    NSImage::imageWithSystemSymbolName_accessibilityDescription(&NSString::from_str(name), None)
}

fn set_frame(view: &NSView, x: f64, y: f64, width: f64, height: f64) {
    let frame = NSRect::new(NSPoint::new(x, y), NSSize::new(width, height));
    if view.frame() != frame {
        view.setFrame(frame);
    }
}
