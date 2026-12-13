use crate::content_blocking::{AD_HOSTS, SiteExceptions, web_host};
use cef::rc::Rc as _;
use cef::{
    Browser, CefString, ImplBrowser, ImplFrame, ImplRequest, ImplResourceRequestHandler, Request,
    ResourceRequestHandler, ResourceType, ReturnValue, WrapResourceRequestHandler,
};
use std::sync::{Arc, RwLock};
use url::Url;

pub(super) type SharedSiteExceptions = Arc<RwLock<SiteExceptions>>;

pub(super) fn blocked_resource(
    exceptions: &SharedSiteExceptions,
    browser: &Browser,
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
    if !AD_HOSTS.contains(&destination_host) {
        return None;
    }
    // Frames share the exception of the top-level page. With no known page the
    // request context cannot tell whether an exception applies.
    let top = Url::parse(&CefString::from(&browser.main_frame()?.url()).to_string()).ok()?;
    let top_host = web_host(&top)?;
    let allowed = exceptions
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .contains(top_host);
    if allowed || top_host == destination_host {
        return None;
    }
    Some(CancelAd::new())
}

cef::wrap_resource_request_handler! {
    struct CancelAd {}
    impl ResourceRequestHandler {
        fn on_before_resource_load(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut cef::Frame>,
            _request: Option<&mut Request>,
            _callback: Option<&mut cef::Callback>,
        ) -> ReturnValue {
            ReturnValue::CANCEL
        }
    }
}
