mod isolated_script;
mod lifetime;
mod link_menu;
mod page_keyboard;
mod peek_gesture;

use cef::rc::Rc as _;
use cef::{
    Browser, Client, DisplayHandler, DownloadImageCallback, FindHandler, ImplBinaryValue,
    ImplBrowser, ImplBrowserHost, ImplClient, ImplDisplayHandler, ImplDownloadImageCallback,
    ImplFindHandler, ImplImage, WrapClient, WrapDisplayHandler, WrapDownloadImageCallback,
    WrapFindHandler,
};
use cef::{CefString, CefStringList};
use cef::{
    ImplFrame, ImplLoadHandler, ImplRequestHandler, LoadHandler, RequestHandler, TerminationStatus,
    WrapLoadHandler, WrapRequestHandler,
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
use watra_engine_api::PageEvent;

pub use isolated_script::install_isolated_document_binding;
pub use lifetime::{BrowserTracker, TabLifetime};
pub use link_menu::LinkMenuLabels;
pub use peek_gesture::install_peek_gesture;

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct FindResult {
    pub browser_id: i32,
    pub request_id: i32,
    pub count: i32,
    pub ordinal: i32,
}

pub enum FindEvent {
    Result(FindResult),
    DocumentChanged { browser_id: i32 },
}

cef::wrap_find_handler! {
    struct FindResults { report: Rc<dyn Fn(FindEvent)> }
    impl FindHandler {
        fn on_find_result(
            &self,
            browser: Option<&mut cef::Browser>,
            request_id: i32,
            count: i32,
            _selection: Option<&cef::Rect>,
            ordinal: i32,
            final_update: i32,
        ) {
            if let Some(browser) = browser && browser.is_popup() == 0 && final_update != 0 {
                (self.report)(FindEvent::Result(FindResult {
                    browser_id: browser.identifier(), request_id, count, ordinal,
                }));
            }
        }
    }
}

type MainDocumentStarted = dyn Fn(&Browser, &str);
type MainFrameLoaded = dyn Fn(&cef::Frame, &str, i32);

pub struct NavigationCallbacks {
    pub finished: Rc<dyn Fn()>,
    pub main_document_started: Rc<MainDocumentStarted>,
    pub main_document_loaded: Rc<dyn Fn(&Browser)>,
    pub find_event: Rc<dyn Fn(FindEvent)>,
    pub main_frame_loaded: Rc<MainFrameLoaded>,
    pub media_access_changed: Rc<dyn Fn(bool)>,
}

struct FaviconState {
    lifetime: Rc<TabLifetime>,
    image: Rc<dyn Fn(Vec<u8>)>,
    clear: Rc<dyn Fn()>,
    report: Rc<dyn Fn(String)>,
    generation: Cell<u64>,
    origin: RefCell<Option<String>>,
}

cef::wrap_client! {
    struct BrowserClient {
        favicon: Rc<FaviconState>,
        page_event: Rc<dyn Fn(PageEvent)>,
        navigation: Rc<NavigationCallbacks>,
        link_menu: Option<cef::ContextMenuHandler>,
        downloads: Option<cef::DownloadHandler>,
        permissions: Option<cef::PermissionHandler>,
    }
    impl Client {
        fn life_span_handler(&self) -> Option<cef::LifeSpanHandler> {
            Some(lifetime::handler(self.favicon.lifetime.clone()))
        }
        fn load_handler(&self) -> Option<LoadHandler> {
            Some(PageAppearance::new(
                self.page_event.clone(),
                self.navigation.clone(),
                self.favicon.clone(),
            ))
        }
        fn permission_handler(&self) -> Option<cef::PermissionHandler> { self.permissions.clone() }
        fn download_handler(&self) -> Option<cef::DownloadHandler> {
            self.downloads.clone()
        }
        fn find_handler(&self) -> Option<FindHandler> {
            Some(FindResults::new(self.navigation.find_event.clone()))
        }
        fn display_handler(&self) -> Option<DisplayHandler> {
            Some(PageDisplay::new(self.favicon.clone(), self.page_event.clone(), self.navigation.clone()))
        }
        fn context_menu_handler(&self) -> Option<cef::ContextMenuHandler> {
            self.link_menu.clone()
        }
        fn request_handler(&self) -> Option<RequestHandler> {
            Some(RendererAvailability::new(self.page_event.clone()))
        }
        fn keyboard_handler(&self) -> Option<cef::KeyboardHandler> {
            Some(page_keyboard::handler(self.page_event.clone(), self.link_menu.is_none()))
        }
    }
}

pub struct ClientInteractions {
    pub permissions: Option<cef::PermissionHandler>,
    pub link_menu_labels: Option<LinkMenuLabels>,
    pub downloads: Option<cef::DownloadHandler>,
}

/// Creates a CEF client with lifetime tracking and Watra's scrollbar styling.
pub fn create_client(
    lifetime: Rc<TabLifetime>,
    favicon: Rc<dyn Fn(Vec<u8>)>,
    favicon_clear: Rc<dyn Fn()>,
    report: Rc<dyn Fn(String)>,
    page_event: Rc<dyn Fn(PageEvent)>,
    navigation: NavigationCallbacks,
    interactions: ClientInteractions,
) -> cef::Client {
    let link_menu = interactions
        .link_menu_labels
        .map(|labels| link_menu::handler(labels, page_event.clone()));
    BrowserClient::new(
        Rc::new(FaviconState {
            lifetime,
            image: favicon,
            clear: favicon_clear,
            report,
            generation: Cell::new(0),
            origin: RefCell::new(None),
        }),
        page_event,
        Rc::new(navigation),
        link_menu,
        interactions.downloads,
        interactions.permissions,
    )
}

cef::wrap_request_handler! {
    struct RendererAvailability {
        page_event: Rc<dyn Fn(PageEvent)>,
    }
    impl RequestHandler {
        fn on_render_process_terminated(
            &self,
            browser: Option<&mut Browser>,
            _status: TerminationStatus,
            _error_code: i32,
            _error_string: Option<&CefString>,
        ) {
            if browser.is_some_and(|browser| browser.is_popup() == 0) {
                (self.page_event)(PageEvent::RendererAvailabilityChanged { available: false });
            }
        }

        fn on_render_view_ready(&self, browser: Option<&mut Browser>) {
            if browser.is_some_and(|browser| browser.is_popup() == 0) {
                (self.page_event)(PageEvent::RendererAvailabilityChanged { available: true });
            }
        }
    }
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
        navigation: Rc<NavigationCallbacks>,
    }
    impl DisplayHandler {
        fn on_media_access_change(&self, browser: Option<&mut Browser>, video: i32, audio: i32) {
            if browser.is_some_and(|browser| browser.is_popup() == 0) && self.favicon.lifetime.is_open() {
                (self.navigation.media_access_changed)(video != 0 || audio != 0);
            }
        }

        fn on_address_change(&self, browser: Option<&mut Browser>, frame: Option<&mut cef::Frame>, url: Option<&CefString>) {
            if browser.is_some_and(|browser| browser.is_popup() == 0)
                && frame.is_some_and(|frame| frame.is_main() != 0)
                && let Some(url) = url
            {
                let url = url.to_string();
                if favicon_origin(&url).is_some() {
                    (self.page_event)(PageEvent::AddressChanged { url });
                }
            }
        }

        fn on_title_change(&self, browser: Option<&mut Browser>, title: Option<&CefString>) {
            if let (Some(browser), Some(title)) = (browser, title)
                && browser.is_popup() == 0
            {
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
            if !self.favicon.lifetime.is_open() { return; }
            let Some(browser) = browser.filter(|browser| browser.is_popup() == 0) else { return; };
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
            if !self.favicon.lifetime.is_open() || self.favicon.generation.get() != self.expected_generation { return; }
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
        navigation: Rc<NavigationCallbacks>,
        favicon: Rc<FaviconState>,
    }
    impl LoadHandler {
        fn on_load_start(&self, browser: Option<&mut Browser>, frame: Option<&mut cef::Frame>, _transition_type: cef::TransitionType) {
            if let Some(browser) = browser
                && browser.is_popup() == 0
                && let Some(frame) = frame
                && frame.is_main() != 0
            {
                (self.page_event)(PageEvent::DocumentStarted);
                (self.navigation.find_event)(FindEvent::DocumentChanged { browser_id: browser.identifier() });
                self.favicon.generation.set(self.favicon.generation.get().wrapping_add(1));
                let url = CefString::from(&frame.url()).to_string();
                (self.navigation.main_document_started)(browser, &url);
                let origin = favicon_origin(&url);
                if self.favicon.origin.replace(origin.clone()) != origin {
                    (self.favicon.clear)();
                }
            }
        }
        fn on_load_end(&self, browser: Option<&mut Browser>, frame: Option<&mut cef::Frame>, status: i32) {
            if let (Some(browser), Some(frame)) = (browser, frame) && frame.is_main() != 0 {
                let url = CefString::from(&frame.url()).to_string();
                if browser.is_popup() == 0 {
                    (self.navigation.main_frame_loaded)(frame, &url, status);
                }
                if status >= 100 && url::Url::parse(&url).is_ok_and(|parsed| matches!(parsed.scheme(), "http" | "https")) {
                    (self.navigation.finished)();
                    // Popups share the request context and can inherit the opener's client.
                    if browser.is_popup() == 0 {
                        (self.navigation.main_document_loaded)(browser);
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
