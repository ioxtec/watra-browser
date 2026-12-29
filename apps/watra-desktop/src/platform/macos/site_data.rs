use crate::site_data::{Outcome, Request, Sites, Task, origin};
use cef::rc::Rc as _;
use cef::{
    Browser, CefString, CompletionCallback, Cookie, CookieVisitor, DevToolsMessageObserver,
    ImplBrowser, ImplBrowserHost, ImplCompletionCallback, ImplCookieManager, ImplCookieVisitor,
    ImplDevToolsMessageObserver, ImplDictionaryValue, ImplRequestContext, RequestContext,
    WrapCompletionCallback, WrapCookieVisitor, WrapDevToolsMessageObserver,
};
use std::{
    cell::Cell,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
};

pub(super) fn start(context: &RequestContext, browser: &Browser, request: Request) -> Option<Task> {
    let mut actual = browser.host()?.request_context()?;
    if context.is_global() != 0 || context.is_same(Some(&mut actual)) == 0 {
        return None;
    }
    match request {
        Request::Scan(sites) => scan(context, sites),
        Request::Clear(site) => clear(browser, &site),
        Request::Cache => {
            let done = Arc::new(AtomicBool::new(false));
            let mut callback = CacheCleared::new(done.clone());
            context.clear_http_cache(Some(&mut callback));
            Some(Box::new(move || {
                done.load(Ordering::Acquire).then_some(Outcome::Cleared)
            }))
        }
    }
}

cef::wrap_completion_callback! {
    struct CacheCleared { done: Arc<AtomicBool> }
    impl CompletionCallback {
        fn on_complete(&self) {
            self.done.store(true, Ordering::Release);
        }
    }
}

cef::wrap_cookie_visitor! {
    struct Domains { sender: mpsc::Sender<String> }
    impl CookieVisitor {
        fn visit(&self, cookie: Option<&Cookie>, _count: i32, _total: i32, _delete: Option<&mut i32>) -> i32 {
            if let Some(cookie) = cookie {
                let _ = self.sender.send(cookie.domain.to_string());
            }
            1
        }
    }
}

fn scan(context: &RequestContext, mut sites: Sites) -> Option<Task> {
    // CEF releases the visitor even for an empty jar. Never copy cookie values.
    let (sender, receiver) = mpsc::channel();
    let mut visitor = Domains::new(sender);
    if context
        .cookie_manager(None)?
        .visit_all_cookies(Some(&mut visitor))
        == 0
    {
        return None;
    }
    let path = CefString::from(&context.cache_path()).to_string();
    let (send, offline) = mpsc::channel();
    std::thread::Builder::new()
        .name("offline-sites".into())
        .spawn(move || {
            let origins = (!path.is_empty())
                .then(|| super::offline_sites::read(std::path::Path::new(&path)))
                .flatten();
            let _ = send.send(origins);
        })
        .ok()?;
    let mut domains = std::collections::BTreeMap::<String, usize>::new();
    Some(Box::new(move || {
        loop {
            match receiver.try_recv() {
                Ok(domain) => {
                    *domains
                        .entry(domain.trim_start_matches('.').to_owned())
                        .or_default() += 1
                }
                Err(mpsc::TryRecvError::Empty) => return None,
                Err(mpsc::TryRecvError::Disconnected) => {
                    let offline = match offline.try_recv() {
                        Ok(origins) => origins,
                        Err(mpsc::TryRecvError::Empty) => return None,
                        Err(mpsc::TryRecvError::Disconnected) => None,
                    };
                    let complete = offline.is_some();
                    for site in offline.into_iter().flatten() {
                        sites.entry(site).or_default().offline = true;
                    }
                    let mut known = std::collections::HashSet::new();
                    for (site, count) in &mut sites {
                        if let Ok(url) = url::Url::parse(site)
                            && let Some(host) = url.host_str()
                        {
                            count.cookies = domains.get(host).copied().unwrap_or_default();
                            known.insert(host.to_owned());
                        }
                    }
                    for (host, count) in &domains {
                        if !known.contains(host)
                            && let Some(site) = origin(&format!("https://{host}"))
                        {
                            sites.entry(site).or_default().cookies = *count;
                        }
                    }
                    return Some(Outcome::Sites(std::mem::take(&mut sites), complete));
                }
            }
        }
    }))
}

struct ResultState {
    pending: Cell<i32>,
    result: Cell<Option<bool>>,
}

cef::wrap_dev_tools_message_observer! {
    struct StorageObserver { state: Rc<ResultState> }
    impl DevToolsMessageObserver {
        fn on_dev_tools_method_result(&self, _browser: Option<&mut Browser>, id: i32, success: i32, _bytes: Option<&[u8]>) {
            if id > 0 && id == self.state.pending.get() {
                self.state.result.set(Some(success != 0));
            }
        }
    }
}

fn clear(browser: &Browser, site: &str) -> Option<Task> {
    if origin(site).as_deref() != Some(site) {
        return None;
    }
    let host = browser.host()?;
    let state = Rc::new(ResultState {
        pending: Cell::new(0),
        result: Cell::new(None),
    });
    let mut observer = StorageObserver::new(state.clone());
    let registration = host.add_dev_tools_message_observer(Some(&mut observer))?;
    let mut params = cef::dictionary_value_create()?;
    if params.set_string(
        Some(&CefString::from("origin")),
        Some(&CefString::from(site)),
    ) == 0
        || params.set_string(
            Some(&CefString::from("storageTypes")),
            Some(&CefString::from("all")),
        ) == 0
    {
        return None;
    }
    let id = host.execute_dev_tools_method(
        0,
        Some(&CefString::from("Storage.clearDataForOrigin")),
        Some(&mut params),
    );
    if id <= 0 {
        return None;
    }
    state.pending.set(id);
    Some(Box::new(move || {
        let _keep_alive = &registration;
        state.result.get().map(|ok| {
            if ok {
                Outcome::Cleared
            } else {
                Outcome::Failed
            }
        })
    }))
}
