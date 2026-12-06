use crate::{
    downloads::{DownloadId, DownloadRow, DownloadState},
    platform::macos::window_chrome::native_window,
};
use block2::RcBlock;
use cef::rc::Rc as _;
use cef::{
    BeforeDownloadCallback, Browser, CefString, DownloadHandler, DownloadItem,
    DownloadItemCallback, ImplBeforeDownloadCallback, ImplBrowser, ImplDownloadHandler,
    ImplDownloadItem, ImplDownloadItemCallback, WrapDownloadHandler,
};
use gpui::Window;
use objc2::MainThreadMarker;
use objc2::rc::{Retained, Weak as WeakObject};
use objc2_app_kit::{NSModalResponse, NSModalResponseOK, NSSavePanel};
use objc2_foundation::NSString;
use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
};

const MAX_TRANSFERS: usize = 32;
const MAX_RECENT_PER_SPACE: usize = 100;

struct Record {
    space: String,
    browser: i32,
    row: DownloadRow,
    cancel: Option<DownloadItemCallback>,
}

struct Destination {
    id: DownloadId,
    callback: BeforeDownloadCallback,
    panel: Option<Retained<NSSavePanel>>,
}

#[derive(Default)]
pub(super) struct Downloads {
    active_tab: Cell<Option<u64>>,
    records: RefCell<Vec<Record>>,
    destination: RefCell<Option<Destination>>,
    revision: Cell<usize>,
}

impl Downloads {
    pub(super) fn handler(self: &Rc<Self>, tab: u64, space: &str) -> DownloadHandler {
        TabDownloads::new(Rc::downgrade(self), tab, space.to_owned())
    }

    pub(super) fn set_active(&self, tab: Option<u64>) {
        self.active_tab.set(tab);
    }

    pub(super) fn revision(&self) -> usize {
        self.revision.get()
    }

    fn changed(&self) {
        self.revision.set(self.revision.get().wrapping_add(1));
    }

    pub(super) fn rows(&self, space: &str) -> Vec<DownloadRow> {
        self.records
            .borrow()
            .iter()
            .rev()
            .filter(|record| record.space == space)
            .map(|record| record.row.clone())
            .collect()
    }

    pub(super) fn holds_tab(&self, tab: u64) -> bool {
        self.records
            .borrow()
            .iter()
            .any(|entry| entry.row.id.tab == tab && entry.row.state.active())
    }

    pub(super) fn cancel(&self, space: &str, id: DownloadId) {
        let callback = self
            .records
            .borrow()
            .iter()
            .find(|entry| {
                entry.space == space
                    && entry.row.id == id
                    && entry.row.state == DownloadState::Transferring
            })
            .and_then(|entry| entry.cancel.clone());
        if let Some(callback) = callback {
            callback.cancel();
        }
    }

    pub(super) fn remove_space(&self, space: &str) {
        let pending = self
            .destination
            .borrow()
            .as_ref()
            .is_some_and(|destination| {
                self.records
                    .borrow()
                    .iter()
                    .any(|entry| entry.row.id == destination.id && entry.space == space)
            });
        if pending {
            self.dismiss_pending_choice();
        }
        let mut records = self.records.borrow_mut();
        let callbacks = records
            .iter_mut()
            .filter(|entry| entry.space == space)
            .filter_map(|entry| entry.cancel.take())
            .collect::<Vec<_>>();
        records.retain(|entry| entry.space != space);
        drop(records);
        for callback in callbacks {
            callback.cancel();
        }
        self.changed();
    }

    pub(super) fn abandon_choice(&self, tab: u64) {
        let id = self
            .records
            .borrow()
            .iter()
            .find(|entry| entry.row.id.tab == tab && entry.row.state == DownloadState::Choosing)
            .map(|entry| entry.row.id);
        if let Some(id) = id {
            self.dismiss_choice(id);
        }
    }

    pub(super) fn reset(&self) {
        self.active_tab.set(None);
        self.dismiss_pending_choice();
        self.records.borrow_mut().clear();
    }

    fn allowed(&self, tab: u64) -> bool {
        if self.active_tab.get() != Some(tab) || self.destination.borrow().is_some() {
            return false;
        }
        self.records
            .borrow()
            .iter()
            .filter(|entry| entry.row.state.active())
            .take(MAX_TRANSFERS)
            .count()
            < MAX_TRANSFERS
    }

    fn start(
        &self,
        tab: u64,
        space: &str,
        browser: i32,
        item: &DownloadItem,
        name: String,
        callback: BeforeDownloadCallback,
    ) -> bool {
        if !self.allowed(tab) {
            return false;
        }
        let id = DownloadId {
            tab,
            item: item.id(),
        };
        let mut records = self.records.borrow_mut();
        if records.iter().any(|entry| entry.row.id == id) {
            return false;
        }
        records.push(Record {
            space: space.to_owned(),
            browser,
            cancel: None,
            row: DownloadRow {
                id,
                name,
                state: DownloadState::Choosing,
                received: 0,
                total: None,
                can_cancel: false,
            },
        });
        self.destination.replace(Some(Destination {
            id,
            callback,
            panel: None,
        }));
        self.changed();
        true
    }

    fn update(
        &self,
        tab: u64,
        browser: Option<i32>,
        item: &DownloadItem,
        callback: Option<DownloadItemCallback>,
    ) {
        let id = DownloadId {
            tab,
            item: item.id(),
        };
        let mut records = self.records.borrow_mut();
        let Some(record) = records
            .iter_mut()
            .find(|entry| entry.row.id == id && browser.is_none_or(|id| id == entry.browser))
        else {
            return;
        };
        if !record.row.state.active() {
            return;
        }
        let state = if item.is_complete() != 0 {
            DownloadState::Complete
        } else if item.is_canceled() != 0 {
            DownloadState::Canceled
        } else if item.is_interrupted() != 0 {
            DownloadState::Failed
        } else {
            record.row.state
        };
        // Chromium can report progress before the save destination is accepted.
        if state == DownloadState::Choosing {
            return;
        }
        let mut row = record.row.clone();
        row.state = state;
        row.received = item.received_bytes().max(0) as u64;
        row.total = u64::try_from(item.total_bytes())
            .ok()
            .filter(|total| *total > 0);
        record.cancel = callback.filter(|_| state == DownloadState::Transferring);
        row.can_cancel = record.cancel.is_some();
        if row != record.row {
            record.row = row;
            if !state.active() {
                let space = record.space.clone();
                Self::trim(&mut records, &space);
            }
            self.changed();
        }
    }

    fn trim(records: &mut Vec<Record>, space: &str) {
        let mut finished = records
            .iter()
            .filter(|entry| entry.space == space && !entry.row.state.active())
            .count();
        records.retain(|entry| {
            if finished > MAX_RECENT_PER_SPACE && entry.space == space && !entry.row.state.active()
            {
                finished -= 1;
                return false;
            }
            true
        });
    }

    pub(super) fn present(self: &Rc<Self>, window: &Window) {
        let destination = self.destination.borrow();
        let Some(choice) = destination.as_ref() else {
            return;
        };
        let id = choice.id;
        let presented = choice.panel.is_some();
        let records = self.records.borrow();
        let name = records
            .iter()
            .find(|entry| entry.row.id == id && entry.row.state == DownloadState::Choosing)
            .map(|entry| entry.row.name.clone());
        drop(records);
        drop(destination);
        let Some(name) = name.filter(|_| self.active_tab.get() == Some(id.tab)) else {
            self.dismiss_choice(id);
            return;
        };
        if presented {
            return;
        }
        let (Some(mtm), Some(parent)) = (MainThreadMarker::new(), native_window(window)) else {
            self.dismiss_choice(id);
            return;
        };
        if parent.attachedSheet().is_some() {
            return;
        }
        // The sheet is attached to the browser, and only its explicit acceptance can supply a path.
        let panel = NSSavePanel::savePanel(mtm);
        panel.setNameFieldStringValue(&NSString::from_str(&name));
        let panel_ref = WeakObject::new(&*panel);
        let downloads = Rc::downgrade(self);
        let completion = RcBlock::new(move |response: NSModalResponse| {
            let path = (response == NSModalResponseOK)
                .then(|| panel_ref.load()?.URL()?.path().map(|path| path.to_string()))
                .flatten();
            if let Some(downloads) = downloads.upgrade() {
                downloads.finish_choice(id, path);
            }
        });
        if let Some(choice) = self.destination.borrow_mut().as_mut() {
            choice.panel = Some(panel.clone());
        }
        panel.beginSheetModalForWindow_completionHandler(&parent, &completion);
    }

    fn dismiss_pending_choice(&self) {
        let id = self.destination.borrow().as_ref().map(|choice| choice.id);
        if let Some(id) = id {
            self.dismiss_choice(id);
        }
    }

    fn dismiss_choice(&self, id: DownloadId) {
        let panel = self
            .destination
            .borrow()
            .as_ref()
            .filter(|choice| choice.id == id)
            .and_then(|choice| choice.panel.clone());
        self.finish_choice(id, None);
        if let Some(panel) = panel
            && let Some(parent) = panel.sheetParent()
        {
            parent.endSheet(&panel);
        }
    }

    fn finish_choice(&self, id: DownloadId, path: Option<String>) {
        let mut pending = self.destination.borrow_mut();
        if pending.as_ref().is_none_or(|choice| choice.id != id) {
            return;
        }
        let Some(choice) = pending.take() else {
            return;
        };
        drop(pending);
        let mut records = self.records.borrow_mut();
        let Some(record) = records
            .iter_mut()
            .find(|entry| entry.row.id == id && entry.row.state == DownloadState::Choosing)
        else {
            return;
        };
        let path = path.filter(|path| {
            self.active_tab.get() == Some(id.tab) && std::path::Path::new(path).is_absolute()
        });
        record.row.state = if let Some(path) = &path {
            if let Some(name) = std::path::Path::new(path)
                .file_name()
                .and_then(|name| name.to_str())
            {
                record.row.name = name.to_owned();
            }
            DownloadState::Transferring
        } else {
            DownloadState::Canceled
        };
        if path.is_none() {
            let space = record.space.clone();
            Self::trim(&mut records, &space);
        }
        drop(records);
        self.changed();
        if let Some(path) = path {
            choice
                .callback
                .cont(Some(&CefString::from(path.as_str())), 0);
        }
    }
}

fn suggested_name(value: &str) -> String {
    let name = value
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
        .chars()
        .filter(|c| !c.is_control())
        .take(200)
        .collect::<String>();
    let name = name.trim();
    if name.is_empty() || matches!(name, "." | "..") {
        "download".into()
    } else {
        name.into()
    }
}

fn allowed_source(url: &str) -> bool {
    url.split_once(':')
        .is_some_and(|(scheme, _)| matches!(scheme, "http" | "https" | "blob" | "data"))
}

cef::wrap_download_handler! {
    struct TabDownloads { downloads: Weak<Downloads>, tab: u64, space: String }
    impl DownloadHandler {
        fn can_download(&self, browser: Option<&mut Browser>, url: Option<&CefString>, _method: Option<&CefString>) -> i32 {
            i32::from(browser.is_some_and(|browser| browser.is_popup() == 0)
                && url.is_some_and(|url| allowed_source(&url.to_string()))
                && self.downloads.upgrade().is_some_and(|downloads| downloads.allowed(self.tab)))
        }

        fn on_before_download(&self, browser: Option<&mut Browser>, item: Option<&mut DownloadItem>, name: Option<&CefString>, callback: Option<&mut BeforeDownloadCallback>) -> i32 {
            if let (Some(downloads), Some(browser), Some(item), Some(callback)) =
                (self.downloads.upgrade(), browser, item, callback)
                && browser.is_popup() == 0 && item.is_valid() != 0
                && allowed_source(&CefString::from(&item.url()).to_string())
            {
                return i32::from(downloads.start(self.tab, &self.space, browser.identifier(), item, suggested_name(&name.map(ToString::to_string).unwrap_or_default()), callback.clone()));
            }
            0
        }

        fn on_download_updated(&self, browser: Option<&mut Browser>, item: Option<&mut DownloadItem>, callback: Option<&mut DownloadItemCallback>) {
            if let (Some(downloads), Some(item)) = (self.downloads.upgrade(), item)
                && item.is_valid() != 0
            {
                downloads.update(self.tab, browser.map(|browser| browser.identifier()), item, callback.cloned());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(tab: u64, item: u32, space: &str, state: DownloadState) -> Record {
        Record {
            space: space.into(),
            browser: 1,
            row: DownloadRow {
                id: DownloadId { tab, item },
                name: "test.txt".into(),
                state,
                received: 0,
                total: None,
                can_cancel: false,
            },
            cancel: None,
        }
    }

    #[test]
    fn download_items_are_scoped_even_when_cef_reuses_ids_between_spaces() {
        let downloads = Downloads::default();
        downloads.records.replace(vec![
            record(1, 1, "first", DownloadState::Transferring),
            record(2, 1, "second", DownloadState::Complete),
        ]);
        assert_eq!(downloads.rows("first")[0].id.tab, 1);
        assert_eq!(downloads.rows("second")[0].id.tab, 2);
        assert!(downloads.holds_tab(1));
        assert!(!downloads.holds_tab(2));

        downloads.remove_space("first");
        assert!(downloads.rows("first").is_empty());
        assert_eq!(downloads.rows("second").len(), 1);
    }

    #[test]
    fn trimming_completed_entries_never_removes_active_transfers() {
        let mut records = vec![record(1, 1, "first", DownloadState::Transferring)];
        records.extend(
            (0..=MAX_RECENT_PER_SPACE as u32)
                .map(|id| record(2, id, "first", DownloadState::Complete)),
        );
        records.push(record(3, 1, "second", DownloadState::Complete));
        Downloads::trim(&mut records, "first");
        assert_eq!(records.len(), MAX_RECENT_PER_SPACE + 2);
        assert_eq!(records[0].row.id.tab, 1);
        assert_eq!(records[1].row.id.item, 1);
        assert_eq!(records.last().unwrap().row.id.tab, 3);
    }

    #[test]
    fn suggested_names_never_supply_a_directory() {
        for (offered, expected) in [
            (r"..\nested/file.txt", "file.txt"),
            ("..", "download"),
            ("a\nb.txt", "ab.txt"),
        ] {
            assert_eq!(suggested_name(offered), expected);
        }
    }
}
