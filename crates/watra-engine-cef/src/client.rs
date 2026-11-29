use cef::rc::Rc as _;
use cef::{
    Browser, Client, DisplayHandler, DownloadImageCallback, ImplBinaryValue, ImplBrowser,
    ImplBrowserHost, ImplClient, ImplDisplayHandler, ImplDownloadImageCallback, ImplImage,
    ImplLifeSpanHandler, LifeSpanHandler, WrapClient, WrapDisplayHandler,
    WrapDownloadImageCallback, WrapLifeSpanHandler,
};
use cef::{CefString, CefStringList};
use cef::{ImplFrame, ImplLoadHandler, LoadHandler, WrapLoadHandler};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
use watra_engine_api::PageEvent;

cef::wrap_life_span_handler! {
    struct BrowserLifetime { closed: Rc<Cell<usize>> }
    impl LifeSpanHandler {
        fn on_before_close(&self, _browser: Option<&mut cef::Browser>) {
            self.closed.set(self.closed.get() + 1);
        }
    }
}

struct FaviconState {
    alive: Rc<Cell<bool>>,
    image: Rc<dyn Fn(Vec<u8>)>,
    clear: Rc<dyn Fn()>,
    report: Rc<dyn Fn(String)>,
    generation: Cell<u64>,
    origin: RefCell<Option<String>>,
}

cef::wrap_client! {
    struct BrowserClient {
        closed: Rc<Cell<usize>>,
        favicon: Rc<FaviconState>,
        page_event: Rc<dyn Fn(PageEvent)>,
    }
    impl Client {
        fn life_span_handler(&self) -> Option<cef::LifeSpanHandler> {
            Some(BrowserLifetime::new(self.closed.clone()))
        }
        fn load_handler(&self) -> Option<LoadHandler> {
            Some(PageAppearance::new(self.page_event.clone(), self.favicon.clone()))
        }
        fn display_handler(&self) -> Option<DisplayHandler> {
            Some(PageDisplay::new(self.favicon.clone(), self.page_event.clone()))
        }
    }
}

/// Creates a CEF client with lifetime tracking and Watra's scrollbar styling.
pub fn create_client(
    closed: Rc<Cell<usize>>,
    alive: Rc<Cell<bool>>,
    favicon: Rc<dyn Fn(Vec<u8>)>,
    favicon_clear: Rc<dyn Fn()>,
    report: Rc<dyn Fn(String)>,
    page_event: Rc<dyn Fn(PageEvent)>,
) -> cef::Client {
    BrowserClient::new(
        closed,
        Rc::new(FaviconState {
            alive,
            image: favicon,
            clear: favicon_clear,
            report,
            generation: Cell::new(0),
            origin: RefCell::new(None),
        }),
        page_event,
    )
}

fn favicon_origin(value: &str) -> Option<String> {
    let url = url::Url::parse(value).ok()?;
    matches!(url.scheme(), "http" | "https").then(|| url.origin().ascii_serialization())
}

fn favicon_candidates(page_url: &str, offered: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut candidates = Vec::new();
    for url in offered {
        if url.len() <= 2048
            && url::Url::parse(&url).is_ok_and(|parsed| matches!(parsed.scheme(), "http" | "https"))
            && !candidates.contains(&url)
        {
            candidates.push(url);
            if candidates.len() == 5 {
                break;
            }
        }
    }
    if let Some(origin) = favicon_origin(page_url) {
        let fallback = format!("{origin}/favicon.ico");
        if !candidates.contains(&fallback) {
            candidates.push(fallback);
        }
    }
    candidates
}

cef::wrap_display_handler! {
    struct PageDisplay {
        favicon: Rc<FaviconState>,
        page_event: Rc<dyn Fn(PageEvent)>,
    }
    impl DisplayHandler {
        fn on_title_change(&self, browser: Option<&mut Browser>, title: Option<&CefString>) {
            if let (Some(browser), Some(title)) = (browser, title) {
                let title = title.to_string().chars().take(watra_engine_api::MAX_PAGE_TITLE_CHARS).collect::<String>();
                if !title.trim().is_empty() {
                    let url = browser.main_frame()
                        .map(|frame| CefString::from(&frame.url()).to_string())
                        .unwrap_or_default();
                    (self.page_event)(PageEvent::TitleChanged { url, title });
                }
            }
        }
        fn on_favicon_urlchange(
            &self,
            browser: Option<&mut Browser>,
            icon_urls: Option<&mut CefStringList>,
        ) {
            if !self.favicon.alive.get() { return; }
            let Some(browser) = browser else { return; };
            let urls: Vec<String> = icon_urls
                .map(|urls| {
                    urls.clone()
                        .into_iter()
                        .take(16)
                        .map(|url| url.as_str().to_owned())
                        .collect()
                })
                .unwrap_or_default();
            (self.favicon.report)(format!("favicon.urls count={}", urls.len()));
            let page_url = browser.main_frame()
                .map(|frame| CefString::from(&frame.url()).to_string())
                .unwrap_or_default();
            let candidates = Rc::new(favicon_candidates(&page_url, urls.iter().cloned()));
            let Some(icon_url) = candidates.first().cloned() else {
                (self.favicon.report)("favicon.url.unavailable".to_owned());
                return;
            };
            let Some(host) = browser.host() else { return; };
            if urls.is_empty() {
                (self.favicon.report)("favicon.fallback.requested".to_owned());
            }
            let mut callback = FaviconDownload::new(self.favicon.clone(), self.favicon.generation.get(), browser.clone(), candidates, 0);
            let icon_url = CefString::from(icon_url.as_str());
            host.download_image(
                Some(&icon_url),
                1,
                32,
                0,
                Some(&mut callback),
            );
        }
    }
}

cef::wrap_download_image_callback! {
    struct FaviconDownload {
        favicon: Rc<FaviconState>,
        expected_generation: u64,
        browser: Browser,
        candidates: Rc<Vec<String>>,
        candidate_index: usize,
    }
    impl DownloadImageCallback {
        fn on_download_image_finished(
            &self,
            _image_url: Option<&CefString>,
            status_code: i32,
            image: Option<&mut cef::Image>,
        ) {
            if !self.favicon.alive.get() || self.favicon.generation.get() != self.expected_generation { return; }
            (self.favicon.report)(format!("favicon.download status={status_code}"));
            if (200..300).contains(&status_code)
                && let Some(image) = image
                && image.is_empty() == 0
            {
                let mut width = 0;
                let mut height = 0;
                if let Some(png) = image.as_png(1.0, 1, Some(&mut width), Some(&mut height)) {
                    let mut bytes = vec![0; png.size()];
                    let copied = png.data(Some(&mut bytes), 0);
                    bytes.truncate(copied.min(bytes.len()));
                    if !bytes.is_empty() {
                        (self.favicon.report)(format!("favicon.encoded size={} dimensions={width}x{height}", bytes.len()));
                        (self.favicon.image)(bytes);
                        return;
                    }
                }
            }
            let next = self.candidate_index + 1;
            let Some(url) = self.candidates.get(next) else { return; };
            let Some(host) = self.browser.host() else { return; };
            (self.favicon.report)(format!("favicon.retry candidate={next}"));
            let mut callback = FaviconDownload::new(self.favicon.clone(), self.expected_generation, self.browser.clone(), self.candidates.clone(), next);
            host.download_image(Some(&CefString::from(url.as_str())), 1, 32, 0, Some(&mut callback));
        }
    }
}

cef::wrap_load_handler! {
    struct PageAppearance {
        page_event: Rc<dyn Fn(PageEvent)>,
        favicon: Rc<FaviconState>,
    }
    impl LoadHandler {
        fn on_load_start(&self, _browser: Option<&mut cef::Browser>, frame: Option<&mut cef::Frame>, _transition_type: cef::TransitionType) {
            if let Some(frame) = frame && frame.is_main() != 0 {
                self.favicon.generation.set(self.favicon.generation.get().wrapping_add(1));
                let url = CefString::from(&frame.url()).to_string();
                let origin = favicon_origin(&url);
                if self.favicon.origin.replace(origin.clone()) != origin {
                    (self.favicon.clear)();
                }
            }
        }
        fn on_load_end(&self, _browser: Option<&mut cef::Browser>, frame: Option<&mut cef::Frame>, status: i32) {
            if let Some(frame) = frame && frame.is_main() != 0 {
                // A completed main-frame response is a visit; subresources are excluded.
                if status >= 100 {
                    let url = CefString::from(&frame.url()).to_string();
                    if url::Url::parse(&url).is_ok_and(|parsed| matches!(parsed.scheme(), "http" | "https")) {
                        (self.page_event)(PageEvent::Loaded { url, http_status: status });
                    }
                }
                // Only style scrollbar chrome; page layout and scrolling remain native.
                let script = r#"(() => {
                    if (document.getElementById('watra-scrollbar-style')) return;
                    const style = document.createElement('style');
                    style.id = 'watra-scrollbar-style';
                    style.textContent = '::-webkit-scrollbar{background:transparent}::-webkit-scrollbar-track{background:transparent}html{scrollbar-color:rgba(130,130,130,.65) transparent}';
                    document.documentElement.appendChild(style);
                })()"#;
                frame.execute_java_script(Some(&cef::CefString::from(script)), None, 0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{favicon_candidates, favicon_origin};

    #[test]
    fn favicon_scope_is_the_web_origin() {
        assert_eq!(
            favicon_origin("https://example.com/a"),
            favicon_origin("https://example.com/b")
        );
        assert_ne!(
            favicon_origin("https://example.com/a"),
            favicon_origin("https://other.example.com/a")
        );
        assert_eq!(favicon_origin("about:blank"), None);
    }

    #[test]
    fn favicon_candidates_try_site_fallback_after_page_icons() {
        let icons = favicon_candidates(
            "https://example.com/article",
            ["https://example.com/icon.png".to_owned()],
        );
        assert_eq!(
            icons,
            [
                "https://example.com/icon.png",
                "https://example.com/favicon.ico"
            ]
        );
        assert!(favicon_candidates("about:blank", Vec::new()).is_empty());
        assert_eq!(
            favicon_candidates(
                "https://example.com",
                ["file:///private/example.png".to_owned()]
            ),
            ["https://example.com/favicon.ico"]
        );
    }
}
