use crate::content_blocking::{AD_HOSTS, BlockedRequests, SiteExceptions, web_host};
use cef::rc::Rc as _;
use cef::{
    Browser, CefString, ImplBrowser, ImplFrame, ImplRequest, ImplResourceRequestHandler, Request,
    ResourceRequestHandler, ResourceType, ReturnValue, WrapResourceRequestHandler,
};
use std::sync::{Arc, RwLock};
use url::Url;

#[derive(Default)]
pub(super) struct SpaceFilter {
    pub(super) exceptions: RwLock<SiteExceptions>,
    pub(super) blocked: std::sync::Mutex<BlockedRequests>,
}

pub(super) type SharedFilter = Arc<SpaceFilter>;

pub(super) fn blocked_resource(
    filter: &SharedFilter,
    browser: &Browser,
    frame: Option<&cef::Frame>,
    initiator: Option<&CefString>,
    request: &Request,
    navigation: bool,
    download: bool,
) -> Option<ResourceRequestHandler> {
    let kind = request.resource_type();
    if download
        || kind == ResourceType::MAIN_FRAME
        || (navigation && kind != ResourceType::SUB_FRAME)
    {
        return None;
    }
    let destination = Url::parse(&CefString::from(&request.url()).to_string()).ok()?;
    let destination_host = web_host(&destination)?;
    let destination_host = AD_HOSTS
        .iter()
        .copied()
        .find(|&host| host == destination_host)?;
    // On the first load CEF's main frame URL can still describe the previous page.
    // Only the main frame's own subresources can use the initiating origin directly.
    let top = if !navigation && frame.is_some_and(|frame| frame.is_main() != 0) {
        initiator
            .and_then(|origin| Url::parse(&origin.to_string()).ok())
            .filter(|url| web_host(url).is_some())
    } else {
        None
    }
    .or_else(|| Url::parse(&CefString::from(&browser.main_frame()?.url()).to_string()).ok())?;
    let top_host = web_host(&top)?;
    let allowed = filter
        .exceptions
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .contains(top_host);
    if allowed || top_host == destination_host {
        return None;
    }
    Some(CancelAd::new(
        filter.clone(),
        top_host.to_owned(),
        destination_host,
    ))
}

cef::wrap_resource_request_handler! {
    struct CancelAd {
        filter: SharedFilter,
        site: String,
        destination: &'static str,
    }
    impl ResourceRequestHandler {
        fn on_before_resource_load(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut cef::Frame>,
            _request: Option<&mut Request>,
            _callback: Option<&mut cef::Callback>,
        ) -> ReturnValue {
            self.filter.blocked.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .record(&self.site, self.destination);
            ReturnValue::CANCEL
        }
    }
}
