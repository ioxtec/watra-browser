use cef::rc::Rc as _;
use cef::{
    Browser, CefString, ContextMenuHandler, ContextMenuParams, EventFlags, Frame, ImplBrowser,
    ImplContextMenuHandler, ImplContextMenuParams, ImplMenuModel, MenuModel,
    WrapContextMenuHandler,
};
use std::rc::Rc;
use watra_engine_api::PageEvent;

const OPEN_LINK_IN_BACKGROUND: i32 = cef::sys::cef_menu_id_t::MENU_ID_USER_FIRST as i32;
const PEEK_AT_LINK: i32 = OPEN_LINK_IN_BACKGROUND + 1;

#[derive(Clone)]
pub struct LinkMenuLabels {
    pub background: String,
    pub peek: String,
}

pub(super) fn handler(
    labels: LinkMenuLabels,
    page_event: Rc<dyn Fn(PageEvent)>,
) -> ContextMenuHandler {
    LinkMenu::new(labels, page_event)
}

fn web_link(
    browser: Option<&mut Browser>,
    params: Option<&mut ContextMenuParams>,
) -> Option<String> {
    if browser.is_none_or(|browser| browser.is_popup() != 0) {
        return None;
    }
    let url = CefString::from(&params?.link_url()).to_string();
    url::Url::parse(&url)
        .is_ok_and(|parsed| matches!(parsed.scheme(), "http" | "https"))
        .then_some(url)
}

cef::wrap_context_menu_handler! {
    struct LinkMenu {
        labels: LinkMenuLabels,
        page_event: Rc<dyn Fn(PageEvent)>,
    }
    impl ContextMenuHandler {
        fn on_before_context_menu(
            &self,
            browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            params: Option<&mut ContextMenuParams>,
            model: Option<&mut MenuModel>,
        ) {
            if let Some(model) = model && web_link(browser, params).is_some() {
                if model.count() > 0 {
                    model.add_separator();
                }
                model.add_item(OPEN_LINK_IN_BACKGROUND, Some(&CefString::from(self.labels.background.as_str())));
                model.add_item(PEEK_AT_LINK, Some(&CefString::from(self.labels.peek.as_str())));
            }
        }

        fn on_context_menu_command(
            &self,
            browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            params: Option<&mut ContextMenuParams>,
            command_id: i32,
            _event_flags: EventFlags,
        ) -> i32 {
            let event: fn(String) -> PageEvent = match command_id {
                OPEN_LINK_IN_BACKGROUND => |url| PageEvent::OpenLinkInBackground { url },
                PEEK_AT_LINK => |url| PageEvent::PeekAtLink { url },
                _ => return 0,
            };
            if let Some(url) = web_link(browser, params) {
                (self.page_event)(event(url));
            }
            1
        }
    }
}
