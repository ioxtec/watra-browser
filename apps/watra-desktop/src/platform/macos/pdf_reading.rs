use crate::renderer_host::{InitialPage, PdfPage};
use std::{
    cell::{Cell, RefCell},
    num::NonZeroU32,
    time::{Duration, Instant},
};

const PDF_RESTORE_TIMEOUT: Duration = Duration::from_secs(2);

struct Position {
    url: String,
    page: NonZeroU32,
}

struct Pending {
    position: Position,
    sent: Option<Instant>,
}

impl Pending {
    fn new(position: Position) -> Self {
        Self {
            position,
            sent: None,
        }
    }

    fn active(&self) -> bool {
        self.sent
            .is_none_or(|sent| sent.elapsed() < PDF_RESTORE_TIMEOUT)
    }
}

/// The latest confirmed PDF position outlives a tab's renderer process.
pub(super) struct PdfReading {
    renderer_alive: Cell<bool>,
    current: RefCell<Option<Position>>,
    restore: RefCell<Option<Pending>>,
}

impl PdfReading {
    pub(super) fn new(page: &InitialPage<'_>) -> Self {
        Self {
            renderer_alive: Cell::new(true),
            current: RefCell::new(None),
            restore: RefCell::new(page.pdf_page.map(|saved| {
                Pending::new(Position {
                    url: page.url.to_owned(),
                    page: saved,
                })
            })),
        }
    }

    pub(super) fn address_changed(&self, url: &str) {
        self.current
            .borrow_mut()
            .take_if(|position| position.url != url);
        self.restore
            .borrow_mut()
            .take_if(|pending| pending.position.url != url);
    }

    pub(super) fn document_started(&self) {
        self.renderer_alive.set(true);
    }

    pub(super) fn not_a_pdf(&self) {
        if self.renderer_alive.get() {
            self.current.take();
            self.restore.take();
        }
    }

    pub(super) fn renderer_stopped(&self) {
        self.renderer_alive.set(false);
        let current = self.current.take();
        let mut restore = self.restore.borrow_mut();
        if let Some(pending) = restore.as_mut().filter(|pending| pending.active()) {
            pending.sent = None;
        } else {
            *restore = current.map(Pending::new);
        }
    }

    pub(super) fn position_for(&self, url: &str) -> Option<NonZeroU32> {
        self.restore
            .borrow()
            .as_ref()
            .filter(|pending| pending.position.url == url && pending.active())
            .map(|pending| pending.position.page)
            .or_else(|| {
                self.current
                    .borrow()
                    .as_ref()
                    .filter(|position| position.url == url)
                    .map(|position| position.page)
            })
    }

    pub(super) fn observed(&self, url: String, current: PdfPage) -> Option<u32> {
        if !self.renderer_alive.get() {
            return None;
        }
        self.address_changed(&url);
        let page = NonZeroU32::new(current.page)?;
        self.current.replace(Some(Position { url, page }));
        let mut restore = self.restore.borrow_mut();
        let pending = restore.as_mut()?;
        let target = pending.position.page.get().min(current.total);
        if target == current.page {
            restore.take();
            return None;
        }
        if pending.sent.is_some() {
            return None;
        }
        pending.sent = Some(Instant::now());
        Some(target)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOCUMENT: &str = "https://example.com/report.pdf";
    const OTHER: &str = "https://example.com/other.pdf";

    fn reading(page: u32) -> PdfReading {
        PdfReading::new(&InitialPage {
            url: DOCUMENT,
            scroll_position: None,
            pdf_page: NonZeroU32::new(page),
        })
    }

    fn observe(reading: &PdfReading, page: u32) -> Option<u32> {
        reading.observed(DOCUMENT.to_owned(), PdfPage { page, total: 3 })
    }

    #[test]
    fn restore_clamps_to_the_document_and_applies_once() {
        let reading = reading(8);
        assert_eq!(reading.position_for(DOCUMENT), NonZeroU32::new(8));
        assert!(reading.position_for(OTHER).is_none());
        assert_eq!(observe(&reading, 1), Some(3));
        assert_eq!(observe(&reading, 3), None);
        assert_eq!(reading.position_for(DOCUMENT), NonZeroU32::new(3));
        assert_eq!(observe(&reading, 1), None);
    }

    #[test]
    fn renderer_restart_retains_the_last_position_for_that_address() {
        let reading = reading(0);
        assert_eq!(observe(&reading, 2), None);
        reading.renderer_stopped();
        assert_eq!(reading.position_for(DOCUMENT), NonZeroU32::new(2));
        assert_eq!(observe(&reading, 2), None);
        reading.not_a_pdf();
        assert_eq!(reading.position_for(DOCUMENT), NonZeroU32::new(2));
        reading.document_started();
        assert_eq!(observe(&reading, 1), Some(2));
        reading.renderer_stopped();
        reading.document_started();
        assert_eq!(observe(&reading, 1), Some(2));
        reading.address_changed(OTHER);
        assert!(reading.position_for(DOCUMENT).is_none());
        assert_eq!(observe(&reading, 1), None);
        reading.not_a_pdf();
        assert!(reading.position_for(DOCUMENT).is_none());
    }
}
