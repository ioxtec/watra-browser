use crate::{renderer_host::InitialPage, session_store::ScrollPosition};
use cef::rc::Rc as _;
use cef::{
    Browser, CefString, DevToolsMessageObserver, Frame, ImplBrowser, ImplBrowserHost,
    ImplDevToolsMessageObserver, ImplFrame, WrapDevToolsMessageObserver,
};
use serde::Deserialize;
use std::{
    cell::{Cell, OnceCell, RefCell},
    rc::{Rc, Weak},
    time::{Duration, Instant},
};

const SAMPLE_TIMEOUT: Duration = Duration::from_secs(2);
const RESTORE_TIMEOUT: Duration = Duration::from_secs(2);
const RESTORE_SCRIPT: &str = include_str!("restore_page_scroll.js");

struct Sample {
    id: i32,
    url: String,
    requested_at: Instant,
}

pub(super) struct PageScroll {
    restore: RefCell<Option<(String, ScrollPosition)>>,
    position: RefCell<Option<(String, ScrollPosition)>>,
    settling_until: Cell<Option<Instant>>,
    pending: RefCell<Option<Sample>>,
    next_id: Cell<i32>,
    loaded: Cell<bool>,
}

impl PageScroll {
    pub(super) fn new(page: &InitialPage<'_>) -> Self {
        Self {
            restore: RefCell::new(
                page.scroll_position
                    .map(|position| (page.url.into(), position)),
            ),
            position: RefCell::new(None),
            settling_until: Cell::new(None),
            pending: RefCell::new(None),
            next_id: Cell::new(1),
            loaded: Cell::new(false),
        }
    }

    pub(super) fn document_started(&self) {
        self.stop_sampling();
        self.position.take();
    }

    pub(super) fn renderer_stopped(&self) {
        self.stop_sampling();
        if let Some(position) = self.position.take() {
            self.restore.replace(Some(position));
        }
    }

    fn stop_sampling(&self) {
        self.loaded.set(false);
        self.settling_until.set(None);
        self.pending.take();
    }

    pub(super) fn load_finished(&self, frame: &Frame, url: &str, status: i32) {
        if !is_web_url(url) {
            return;
        }
        let loaded = (200..400).contains(&status);
        self.loaded.set(loaded);
        if let Some((saved_url, position)) = self.take_restore(url, loaded) {
            let ScrollPosition { x, y } = position;
            // Guard against a different document replacing the frame before the script runs.
            let url_literal = serde_json::Value::String(saved_url.clone()).to_string();
            let timeout_ms = RESTORE_TIMEOUT.as_millis();
            let script = format!("({RESTORE_SCRIPT})({url_literal}, {x}, {y}, {timeout_ms});");
            self.position.replace(Some((saved_url, position)));
            self.settling_until
                .set(Some(Instant::now() + RESTORE_TIMEOUT));
            frame.execute_java_script(Some(&CefString::from(script.as_str())), None, 0);
        }
    }

    fn take_restore(&self, url: &str, loaded: bool) -> Option<(String, ScrollPosition)> {
        let mut restore = self.restore.borrow_mut();
        if restore
            .as_ref()
            .is_some_and(|(saved_url, _)| saved_url != url)
        {
            restore.take();
        }
        if loaded { restore.take() } else { None }
    }

    pub(super) fn position_for(&self, url: &str) -> Option<ScrollPosition> {
        self.position
            .borrow()
            .as_ref()
            .or(self.restore.borrow().as_ref())
            .filter(|(saved_url, _)| saved_url == url)
            .map(|(_, position)| *position)
            .filter(|position| position.x != 0 || position.y != 0)
    }

    pub(super) fn sample_pending(&self) -> bool {
        self.pending.borrow().is_some()
    }

    pub(super) fn sample(
        self: &Rc<Self>,
        browser: &Browser,
        registration: &OnceCell<cef::Registration>,
    ) {
        let now = Instant::now();
        if !self.loaded.get()
            || self
                .pending
                .borrow()
                .as_ref()
                .is_some_and(|sample| now.duration_since(sample.requested_at) < SAMPLE_TIMEOUT)
        {
            return;
        }
        let (Some(host), Some(url)) = (browser.host(), web_address(browser)) else {
            return;
        };
        if registration.get().is_none() {
            let mut observer = LayoutMetricsObserver::new(Rc::downgrade(self));
            let Some(observer) = host.add_dev_tools_message_observer(Some(&mut observer)) else {
                return;
            };
            let _ = registration.set(observer);
        }
        let id = self.next_id.get();
        self.next_id.set(id.checked_add(1).unwrap_or(1));
        self.pending.replace(Some(Sample {
            id,
            url,
            requested_at: now,
        }));
        // This is a local CEF call. It does not open a DevTools window or listener.
        if host.execute_dev_tools_method(id, Some(&CefString::from("Page.getLayoutMetrics")), None)
            == 0
        {
            self.pending.take();
        }
    }

    fn observed(&self, browser: &Browser, message_id: i32, result: Option<&[u8]>) {
        if self
            .pending
            .borrow()
            .as_ref()
            .is_none_or(|sample| sample.id != message_id)
        {
            return;
        }
        let Some(sample) = self.pending.take() else {
            return;
        };
        if !self.loaded.get() || web_address(browser).as_deref() != Some(&sample.url) {
            return;
        }
        if let Some(position) = result.and_then(parse_metrics) {
            self.record_position(sample.url, position);
        }
    }

    fn record_position(&self, url: String, position: ScrollPosition) {
        // Keep the intended offset durable while the initial document can still grow.
        if self
            .settling_until
            .get()
            .is_some_and(|deadline| Instant::now() < deadline)
            && self
                .position_for(&url)
                .is_some_and(|target| target != position)
        {
            return;
        }
        self.settling_until.set(None);
        self.position.replace(Some((url, position)));
    }
}

fn web_address(browser: &Browser) -> Option<String> {
    let url = CefString::from(&browser.main_frame()?.url()).to_string();
    is_web_url(&url).then_some(url)
}

fn is_web_url(url: &str) -> bool {
    url::Url::parse(url).is_ok_and(|url| matches!(url.scheme(), "http" | "https"))
}

fn parse_metrics(bytes: &[u8]) -> Option<ScrollPosition> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Viewport {
        page_x: i32,
        page_y: i32,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct LayoutMetrics {
        css_layout_viewport: Viewport,
    }

    if bytes.len() > 4096 {
        return None;
    }
    let viewport = serde_json::from_slice::<LayoutMetrics>(bytes)
        .ok()?
        .css_layout_viewport;
    Some(ScrollPosition {
        x: viewport.page_x,
        y: viewport.page_y,
    })
}

cef::wrap_dev_tools_message_observer! {
    struct LayoutMetricsObserver { scroll: Weak<PageScroll> }
    impl DevToolsMessageObserver {
        fn on_dev_tools_method_result(
            &self,
            browser: Option<&mut Browser>,
            message_id: i32,
            success: i32,
            result: Option<&[u8]>,
        ) {
            if let (Some(scroll), Some(browser)) = (self.scroll.upgrade(), browser) {
                scroll.observed(browser, message_id, result.filter(|_| success != 0));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = "https://example.test/article";
    const POSITION: ScrollPosition = ScrollPosition { x: 30, y: 1200 };

    #[test]
    fn a_stopped_renderer_restores_its_last_sample_on_successful_reload() {
        let scroll = PageScroll::new(&InitialPage {
            url: PAGE,
            scroll_position: None,
        });
        scroll.position.replace(Some((PAGE.into(), POSITION)));

        scroll.renderer_stopped();
        scroll.document_started();

        assert_eq!(scroll.position_for(PAGE), Some(POSITION));
        assert_eq!(scroll.take_restore(PAGE, false), None);
        assert_eq!(
            scroll.take_restore(PAGE, true),
            Some((PAGE.into(), POSITION))
        );
        assert_eq!(scroll.take_restore(PAGE, true), None);
    }

    #[test]
    fn a_different_page_discards_the_stopped_renderers_scroll() {
        let scroll = PageScroll::new(&InitialPage {
            url: PAGE,
            scroll_position: None,
        });
        scroll.position.replace(Some((PAGE.into(), POSITION)));

        scroll.renderer_stopped();
        scroll.document_started();

        assert_eq!(
            scroll.take_restore("https://example.test/other", true),
            None
        );
        assert_eq!(scroll.position_for(PAGE), None);
    }

    #[test]
    fn intermediate_layout_samples_do_not_erase_the_offset_being_restored() {
        let scroll = PageScroll::new(&InitialPage {
            url: PAGE,
            scroll_position: None,
        });
        let top = ScrollPosition { x: 0, y: 0 };
        scroll.position.replace(Some((PAGE.into(), POSITION)));
        scroll
            .settling_until
            .set(Some(Instant::now() + RESTORE_TIMEOUT));

        scroll.record_position(PAGE.into(), top);
        assert_eq!(scroll.position_for(PAGE), Some(POSITION));

        scroll.record_position(PAGE.into(), POSITION);
        scroll.record_position(PAGE.into(), top);
        assert_eq!(scroll.position_for(PAGE), None);

        scroll.position.replace(Some((PAGE.into(), POSITION)));
        scroll.settling_until.set(Some(Instant::now()));
        scroll.record_position(PAGE.into(), top);
        assert_eq!(scroll.position_for(PAGE), None);
    }
}
