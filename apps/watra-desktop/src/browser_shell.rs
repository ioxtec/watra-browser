mod address_bar;
mod address_display;
mod background_tabs;
mod chrome;
pub(crate) mod new_tab;
mod page_link;
mod pinned_tabs;
mod sidebar;
#[cfg(target_os = "macos")]
#[path = "platform/macos/sidebar_tracking.rs"]
mod sidebar_tracking;
mod spaces;
mod tab_closing;
mod tab_order;
mod toolbar;

pub(crate) use page_link::LinkFormat;
#[cfg(target_os = "macos")]
pub(crate) use sidebar_tracking::spawn as start_pointer_tracking;
pub(crate) use tab_order::TabMoveDirection;

use crate::{
    address_suggestions::{AddressAction, AddressCandidate, TabTarget},
    browser_session::NavigationCore,
    history::{HistoryStore, Visit},
    localization::Localization,
    motion::Transition,
    renderer_host::{RendererHost, RendererLayout},
    session_store::{
        MAX_SIDEBAR_WIDTH, MAX_TABS_PER_SPACE, MIN_SIDEBAR_WIDTH, SavedClosedTab, SavedSession,
        SavedSpace, SavedTab, SessionPersistence,
    },
    space_appearance::{SpaceAppearance, SpaceIcon, SpaceTheme},
};
use gpui::{prelude::*, *};
use raw_window_handle::HasWindowHandle;
use std::{
    cell::{Cell, RefCell},
    cmp::Reverse,
    collections::HashMap,
    rc::Rc,
    sync::Arc,
    time::Instant,
};
use uuid::Uuid;
use watra_core::BrowserCore;
use watra_engine_api::{BrowserEngine, MAX_PAGE_TITLE_CHARS};

type BrowserSession = BrowserCore<Box<dyn BrowserEngine>>;

pub(crate) struct BrowserTab {
    pub(crate) id: u64,
    stable_id: String,
    pub(crate) title: String,
    restored_url: Option<String>,
    pub(crate) pinned_url: Option<String>,
    session: Option<BrowserSession>,
    last_active: Option<Instant>,
    renderer_stopped: bool,
    pub(crate) audio_muted: bool,
}

struct BrowserSpace {
    id: String,
    name: String,
    appearance: SpaceAppearance,
    active_tab: u64,
    tabs: Vec<BrowserTab>,
    recently_closed: Vec<SavedClosedTab>,
    tab_list_scroll: sidebar::TabListScroll,
}

impl From<&SavedSpace> for BrowserSpace {
    fn from(saved: &SavedSpace) -> Self {
        Self {
            id: saved.id.clone(),
            name: saved.name.clone(),
            appearance: saved.appearance,
            active_tab: saved.active_tab_id,
            tabs: saved.tabs.iter().map(BrowserTab::from).collect(),
            recently_closed: saved.recently_closed.clone(),
            tab_list_scroll: sidebar::TabListScroll::default(),
        }
    }
}

impl From<&SavedTab> for BrowserTab {
    fn from(saved: &SavedTab) -> Self {
        Self {
            id: saved.runtime_id,
            stable_id: saved.id.clone(),
            title: bounded_title(&saved.title),
            restored_url: saved.url.clone(),
            pinned_url: saved.pinned_url.clone(),
            session: None,
            last_active: None,
            renderer_stopped: false,
            audio_muted: false,
        }
    }
}

pub(crate) type FaviconStore = Rc<std::cell::RefCell<HashMap<u64, Arc<Image>>>>;

fn bounded_title(title: &str) -> String {
    title.chars().take(MAX_PAGE_TITLE_CHARS).collect()
}

fn is_web_url(url: &str) -> bool {
    url::Url::parse(url).is_ok_and(|parsed| matches!(parsed.scheme(), "http" | "https"))
}

/// Shared address editor signals cross the native AppKit and GPUI boundary.
pub(crate) struct AddressInteraction {
    pub(crate) editing: Rc<Cell<bool>>,
    pub(crate) pending_action: Rc<RefCell<Option<AddressAction>>>,
}

pub(crate) struct BrowserProfile {
    pub(crate) session: SavedSession,
    pub(crate) store: Option<Arc<SessionPersistence>>,
    pub(crate) history: Option<Rc<HistoryStore>>,
}

#[derive(Clone, Copy)]
pub(crate) enum HistoryTarget {
    CurrentTab,
    NewTab,
}

struct PendingHistoryVisit {
    space_id: String,
    url: String,
    target: HistoryTarget,
}

pub(crate) struct BrowserShell {
    renderer: Box<dyn RendererHost>,
    sidebar_open: bool,
    sidebar_width: f32,
    new_tabs_first: bool,
    automatic_picture_in_picture: bool,
    sidebar_transition: Transition,
    sidebar_progress: f32,
    reduce_motion: bool,
    resizing_sidebar: bool,
    resize_offset: f32,
    divider_hovered: bool,
    navigation_core: NavigationCore,
    address_editing: std::rc::Rc<Cell<bool>>,
    rendered_address_editing: bool,
    address_hovered: bool,
    address_hover: Transition,
    address_hover_progress: f32,
    navigation_controls: Option<(bool, bool, bool)>,
    address_focus_pending: bool,
    address_tabs_only: bool,
    address_url: String,
    address_editor_url: String,
    pending_address_action: Rc<RefCell<Option<AddressAction>>>,
    pub(crate) tabs: Vec<BrowserTab>,
    recently_closed: Vec<SavedClosedTab>,
    pub(crate) active_tab: u64,
    next_tab_id: u64,
    profile_id: String,
    history: Option<Rc<HistoryStore>>,
    session_store: Option<Arc<SessionPersistence>>,
    session_save_error: Option<&'static str>,
    space_id: String,
    space_name: String,
    appearance: SpaceAppearance,
    space_picker_open: bool,
    inactive_spaces: Vec<BrowserSpace>,
    space_order: Vec<String>,
    space_scroll: ScrollHandle,
    tab_list_scroll: sidebar::TabListScroll,
    pending_space_id: Option<String>,
    space_storage_issue: Option<String>,
    pending_tab_id: Option<u64>,
    pending_history_visit: Option<PendingHistoryVisit>,
    pending_space_focus: bool,
    pending_space_picker: bool,
    pending_close_active_space: bool,
    pub(crate) favicons: FaviconStore,
    pub(crate) favicon_revision: Rc<Cell<usize>>,
    pub(crate) rendered_favicon_revision: usize,
    pub(crate) localization: Localization,
    pub(crate) settings_window: Option<WindowHandle<crate::settings::SettingsView>>,
}

impl BrowserShell {
    pub(crate) fn new(
        mut renderer: Box<dyn RendererHost>,
        navigation_core: NavigationCore,
        address: AddressInteraction,
        favicons: FaviconStore,
        favicon_revision: Rc<Cell<usize>>,
        localization: Localization,
        profile: BrowserProfile,
    ) -> Self {
        let BrowserProfile {
            session: saved,
            store: session_store,
            history,
        } = profile;
        let space = saved.active_space();
        let restored_url = space
            .tabs
            .iter()
            .find(|tab| tab.runtime_id == space.active_tab_id)
            .and_then(|tab| tab.url.as_deref());
        let new_tab_label = localization.text("new-tab");
        let address_url = restored_url
            .map(|url| address_display::format(url, &new_tab_label))
            .unwrap_or_else(|| localization.text("address-placeholder"));
        let address_editor_url = restored_url.unwrap_or_default().to_owned();
        let tabs = space.tabs.iter().map(BrowserTab::from).collect();
        let inactive_spaces = saved
            .spaces
            .iter()
            .filter(|candidate| candidate.id != space.id)
            .map(BrowserSpace::from)
            .collect();
        let space_order = saved.spaces.iter().map(|space| space.id.clone()).collect();
        let space_scroll = ScrollHandle::new();
        if let Some(index) = saved
            .spaces
            .iter()
            .position(|candidate| candidate.id == space.id)
        {
            space_scroll.scroll_to_item(index);
        }
        renderer.set_automatic_picture_in_picture(saved.automatic_picture_in_picture);
        Self {
            renderer,
            sidebar_open: saved.sidebar_open,
            sidebar_width: f32::from(
                saved
                    .sidebar_width
                    .clamp(MIN_SIDEBAR_WIDTH, MAX_SIDEBAR_WIDTH),
            ),
            new_tabs_first: saved.new_tabs_first,
            automatic_picture_in_picture: saved.automatic_picture_in_picture,
            sidebar_transition: Transition::new(f32::from(saved.sidebar_open)),
            sidebar_progress: f32::from(saved.sidebar_open),
            reduce_motion: false,
            resizing_sidebar: false,
            resize_offset: 0.,
            divider_hovered: false,
            navigation_core,
            address_editing: address.editing,
            pending_address_action: address.pending_action,
            rendered_address_editing: false,
            address_hovered: false,
            address_hover: Transition::new(0.),
            address_hover_progress: 0.,
            navigation_controls: None,
            address_focus_pending: false,
            address_tabs_only: false,
            address_url,
            address_editor_url,
            tabs,
            recently_closed: space.recently_closed.clone(),
            active_tab: space.active_tab_id,
            next_tab_id: saved.next_tab_id,
            profile_id: saved.profile_id.clone(),
            history,
            session_store,
            session_save_error: None,
            space_id: space.id.clone(),
            space_name: space.name.clone(),
            appearance: space.appearance,
            space_picker_open: false,
            inactive_spaces,
            space_order,
            space_scroll,
            tab_list_scroll: sidebar::TabListScroll::default(),
            pending_space_id: None,
            space_storage_issue: None,
            pending_tab_id: None,
            pending_history_visit: None,
            pending_space_focus: false,
            pending_space_picker: false,
            pending_close_active_space: false,
            favicons,
            favicon_revision,
            rendered_favicon_revision: 0,
            localization,
            settings_window: None,
        }
    }

    pub(crate) fn focus_address(&mut self) {
        self.request_address_focus(false);
    }

    pub(crate) fn focus_tab_search(&mut self) {
        self.request_address_focus(true);
    }

    fn request_address_focus(&mut self, tabs_only: bool) {
        self.renderer.close_find();
        self.address_editing.set(true);
        self.rendered_address_editing = true;
        self.address_focus_pending = true;
        self.address_tabs_only = tabs_only;
    }

    pub(crate) fn focus_find(&mut self, window: &Window) {
        if self.active_renderer_stopped() {
            return;
        }
        let Ok(handle) = HasWindowHandle::window_handle(window) else {
            return;
        };
        self.dismiss_address_editor();
        self.renderer.focus_find(handle.as_raw());
        self.sync_renderer_layout(window);
    }

    pub(crate) fn step_find(&self, forward: bool) {
        self.renderer.step_find(forward);
    }

    pub(crate) fn dismiss_address_editor(&mut self) {
        self.address_editing.set(false);
        self.rendered_address_editing = false;
        self.address_focus_pending = false;
        // A pending AppKit submission belongs to the field being dismissed.
        self.pending_address_action.borrow_mut().take();
    }

    pub(crate) fn sidebar_open(&self) -> bool {
        self.sidebar_open
    }

    pub(crate) fn set_sidebar_open(&mut self, open: bool) {
        if self.sidebar_open != open {
            self.sidebar_open = open;
            self.resizing_sidebar = false;
            self.divider_hovered = false;
            self.space_picker_open &= open;
            self.sidebar_transition
                .animate_to(f32::from(open), if self.reduce_motion { 0 } else { 220 });
            self.sidebar_progress = self.sidebar_transition.value();
        }
    }

    fn set_address_hovered(&mut self, hovered: bool) {
        self.address_hovered = hovered;
        self.address_hover
            .animate_to(f32::from(hovered), if self.reduce_motion { 0 } else { 130 });
    }

    fn sidebar_full_width(&self, viewport_width: f32) -> f32 {
        self.sidebar_width.clamp(
            f32::from(MIN_SIDEBAR_WIDTH),
            maximum_sidebar_width(viewport_width),
        )
    }

    fn visible_sidebar_width(&self, viewport_width: f32) -> f32 {
        (self.sidebar_full_width(viewport_width) * self.sidebar_progress).round()
    }

    fn navigation_state(&self) -> Option<watra_engine_api::BrowserSnapshot> {
        self.navigation_core
            .borrow()
            .as_ref()
            .map(BrowserCore::snapshot)
    }

    pub(crate) fn detach_sessions_for_shutdown(&mut self) {
        self.navigation_core.borrow_mut().take();
        for tab in &mut self.tabs {
            tab.session.take();
        }
        for space in &mut self.inactive_spaces {
            for tab in &mut space.tabs {
                tab.session.take();
            }
        }
        self.renderer.detach_session();
    }

    pub(crate) fn initialize_renderer(&mut self, window: &Window) {
        let Ok(handle) = HasWindowHandle::window_handle(window) else {
            return;
        };
        let layout = self.renderer_layout(window);
        if self.navigation_core.borrow().is_none()
            && let Some(engine) = self.renderer.initialize(
                handle.as_raw(),
                layout,
                &self.space_id,
                self.active_tab,
                &self
                    .tabs
                    .iter()
                    .find(|tab| tab.id == self.active_tab)
                    .and_then(|tab| tab.restored_url.clone())
                    .unwrap_or_else(|| new_tab::url(&self.localization, self.appearance.theme)),
                &self.address_editor_url,
            )
        {
            *self.navigation_core.borrow_mut() = Some(watra_core::BrowserCore::new(engine));
        }
        self.renderer.sync_layout(handle.as_raw(), layout);
    }

    pub(crate) fn sync_renderer_layout(&mut self, window: &Window) {
        let Ok(handle) = HasWindowHandle::window_handle(window) else {
            return;
        };
        self.renderer
            .sync_layout(handle.as_raw(), self.renderer_layout(window));
    }

    fn renderer_layout(&self, window: &Window) -> RendererLayout {
        RendererLayout {
            viewport_width: f32::from(window.viewport_size().width),
            viewport_height: f32::from(window.viewport_size().height),
            sidebar_width: self.visible_sidebar_width(f32::from(window.viewport_size().width)),
        }
    }

    pub(crate) fn focus_renderer_address(&self) {
        let mut tabs: Vec<_> = self
            .tabs
            .iter()
            .filter(|tab| tab.id != self.active_tab)
            .collect();
        if self.address_tabs_only {
            tabs.sort_by_key(|tab| Reverse(tab.last_active));
        }
        let mut candidates: Vec<_> = tabs
            .into_iter()
            .filter_map(|tab| {
                let url = tab
                    .session
                    .as_ref()
                    .and_then(|session| session.snapshot().url);
                match url.as_deref().or(tab.restored_url.as_deref()) {
                    Some(url) if !address_display::is_blank(url) => {
                        AddressCandidate::tab(TabTarget::Open(tab.id), &tab.title, url)
                    }
                    _ => Some(AddressCandidate::blank(
                        tab.id,
                        &self.localization.text("new-tab"),
                    )),
                }
            })
            .collect();
        if self.address_tabs_only {
            candidates.extend(self.recently_closed.iter().filter_map(|tab| {
                AddressCandidate::tab(TabTarget::Closed(tab.id.clone()), &tab.title, &tab.url)
            }));
        } else {
            candidates.extend(
                self.history_visits(&self.space_id, None, 200)
                    .unwrap_or_default()
                    .into_iter()
                    .filter_map(|visit| AddressCandidate::visit(&visit.title, &visit.url)),
            );
        }
        self.renderer
            .focus_address(candidates, self.address_tabs_only);
    }

    pub(crate) fn set_renderer_address(&mut self, url: &str) {
        self.address_editor_url = url.to_owned();
        self.renderer.set_address(url);
    }

    pub(crate) fn begin_window_drag(&self, window: &Window, cx: &mut App) {
        self.renderer.begin_window_drag(window, cx);
    }

    pub(crate) fn go_back(&mut self) {
        self.run_navigation_command(|core| core.go_back());
    }

    pub(crate) fn go_forward(&mut self) {
        self.run_navigation_command(|core| core.go_forward());
    }

    pub(crate) fn reload(&mut self) {
        self.run_navigation_command(|core| {
            if core.snapshot().is_loading {
                core.stop()
            } else {
                core.reload()
            }
        });
    }

    pub(crate) fn reload_page(&mut self) {
        self.run_navigation_command(BrowserCore::reload);
    }

    pub(crate) fn navigate_to(&mut self, url: &str) {
        if let Ok(request) = watra_engine_api::NavigationRequest::new(url) {
            self.run_navigation_command(|core| core.navigate(request));
        }
    }

    pub(crate) fn toggle_active_tab_audio(&mut self) -> bool {
        let Some(tab) = self.tabs.iter().find(|tab| tab.id == self.active_tab) else {
            return false;
        };
        self.set_tab_audio_muted(tab.id, !tab.audio_muted)
    }

    pub(crate) fn set_tab_audio_muted(&mut self, tab_id: u64, muted: bool) -> bool {
        let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == tab_id) else {
            return false;
        };
        if tab.audio_muted == muted || !self.renderer.set_tab_audio_muted(tab_id, muted) {
            return false;
        }
        tab.audio_muted = muted;
        true
    }

    pub(crate) fn create_tab(&mut self, window: &Window) {
        self.create_tab_at(window, None);
    }

    pub(crate) fn automatic_picture_in_picture(&self) -> bool {
        self.automatic_picture_in_picture
    }

    pub(crate) fn set_automatic_picture_in_picture(&mut self, enabled: bool) {
        self.session_save_error = None;
        if let Some(store) = &self.session_store {
            let mut session = self.saved_session();
            session.automatic_picture_in_picture = enabled;
            if let Err(error) = store.write_now(|store| store.checkpoint(session)) {
                self.session_save_error = Some("picture-in-picture-setting-save-failed");
                crate::diagnostics::event(&format!(
                    "picture_in_picture.setting.save_failed={error}"
                ));
                return;
            }
        }
        self.automatic_picture_in_picture = enabled;
        self.renderer.set_automatic_picture_in_picture(enabled);
    }

    pub(crate) fn picture_in_picture_setting_save_failed(&self) -> bool {
        self.session_save_error == Some("picture-in-picture-setting-save-failed")
    }

    pub(crate) fn toggle_picture_in_picture(&mut self) {
        self.renderer.picture_in_picture(self.active_tab, false);
    }

    pub(crate) fn close_picture_in_picture(&mut self) {
        if let Some(tab_id) = self.renderer.picture_in_picture_source() {
            self.renderer.picture_in_picture(tab_id, true);
        }
    }

    pub(crate) fn return_to_picture_in_picture_source(&mut self, window: &Window) -> bool {
        let Some(tab_id) = self.renderer.picture_in_picture_source() else {
            return false;
        };
        let Some((space_id, _)) = self.tab_identity(tab_id) else {
            return false;
        };
        if space_id != self.space_id {
            let space_id = space_id.to_owned();
            self.switch_space(&space_id, window);
        }
        let belongs_to_current_space = self.tabs.iter().any(|tab| tab.id == tab_id);
        if belongs_to_current_space {
            self.activate_tab(tab_id, window);
        }
        belongs_to_current_space
    }

    pub(crate) fn create_tab_at(&mut self, window: &Window, url: Option<&str>) {
        if url.is_none_or(is_web_url) {
            self.open_tab(window, url, None);
        }
    }

    pub(crate) fn open_current_page_in_new_tab(&mut self, window: &Window) {
        let Some(url) = self
            .current_page_url()
            .as_deref()
            .and_then(crate::address_input::web_url_without_user_info)
        else {
            return;
        };
        self.create_tab_at(window, Some(url.as_str()));
    }

    fn new_tab_record(
        &self,
        id: u64,
        url: Option<&str>,
        closed: Option<&SavedClosedTab>,
    ) -> SavedTab {
        SavedTab {
            id: closed.map_or_else(|| Uuid::new_v4().to_string(), |tab| tab.id.clone()),
            runtime_id: id,
            title: closed.map_or_else(
                || {
                    url.and_then(|url| url::Url::parse(url).ok())
                        .and_then(|url| url.host_str().map(str::to_owned))
                        .unwrap_or_else(|| self.localization.text("new-tab"))
                },
                |tab| bounded_title(&tab.title),
            ),
            url: url.map(str::to_owned),
            pinned_url: None,
        }
    }

    fn open_tab(&mut self, window: &Window, url: Option<&str>, closed_index: Option<usize>) {
        if self.tabs.len() >= MAX_TABS_PER_SPACE {
            crate::diagnostics::event("tab.create.limit_reached");
            return;
        }
        let Some(current_index) = self.tabs.iter().position(|tab| tab.id == self.active_tab) else {
            return;
        };
        let id = self.next_tab_id;
        let Some(next_tab_id) = id.checked_add(1) else {
            crate::diagnostics::event("tab.create.id_exhausted");
            return;
        };
        let closed = closed_index.map(|index| &self.recently_closed[index]);
        let tab = self.new_tab_record(id, url, closed);
        let previous_title = self
            .navigation_state()
            .and_then(|snapshot| snapshot.title)
            .map(|title| bounded_title(&title));
        let insertion_index = if self.new_tabs_first {
            0
        } else {
            self.tabs.len()
        };
        self.session_save_error = None;
        if let Some(store) = &self.session_store {
            let mut session = self.saved_session();
            session.next_tab_id = next_tab_id;
            let space = session.active_space_mut();
            space.active_tab_id = id;
            if let Some(title) = &previous_title {
                space.tabs[current_index].title.clone_from(title);
            }
            space.tabs.insert(insertion_index, tab.clone());
            if let Some(index) = closed_index {
                space.recently_closed.remove(index);
            }
            if let Err(error) = store.write_now(|store| store.save(session)) {
                self.session_save_error = Some("tab-open-save-failed");
                crate::diagnostics::event(&format!("tab.open.save_failed={error}"));
                return;
            }
        }

        self.pending_tab_id = None;
        self.store_active_tab_session(current_index);
        if let Some(title) = previous_title {
            self.tabs[current_index].title = title;
        }
        self.next_tab_id = next_tab_id;
        self.tabs.insert(insertion_index, BrowserTab::from(&tab));
        if let Some(index) = closed_index {
            self.recently_closed.remove(index);
        }
        self.active_tab = id;
        let address_was_editing = self.address_editing.get();
        self.dismiss_address_editor();
        self.initialize_renderer(window);
        if self.navigation_core.borrow().is_none() {
            // Hide the previous page while retrying browser creation for the selected tab.
            self.renderer.activate_tab(id, true);
        }
        if let Some(url) = url {
            self.address_url = address_display::format(url, &self.localization.text("new-tab"));
            self.set_renderer_address(url);
        } else {
            self.address_url = self.localization.text("address-placeholder");
            self.set_renderer_address("");
            self.focus_address();
        }
        if address_was_editing {
            self.sync_renderer_layout(window);
        }
    }

    pub(crate) fn spaces(&self) -> Vec<(&str, &str, SpaceAppearance, bool)> {
        self.space_order
            .iter()
            .filter_map(|id| {
                if id == &self.space_id {
                    Some((
                        self.space_id.as_str(),
                        self.space_name.as_str(),
                        self.appearance,
                        true,
                    ))
                } else {
                    self.inactive_spaces
                        .iter()
                        .find(|space| &space.id == id)
                        .map(|space| {
                            (
                                space.id.as_str(),
                                space.name.as_str(),
                                space.appearance,
                                false,
                            )
                        })
                }
            })
            .collect()
    }

    pub(crate) fn active_space_id(&self) -> &str {
        &self.space_id
    }

    pub(crate) fn active_space_name(&self) -> &str {
        &self.space_name
    }

    pub(crate) fn name_of_space(&self, id: &str) -> Option<&str> {
        if id == self.space_id {
            return Some(&self.space_name);
        }
        self.inactive_spaces
            .iter()
            .find(|space| space.id == id)
            .map(|space| space.name.as_str())
    }

    pub(crate) fn has_space(&self, space_id: &str) -> bool {
        self.space_order.iter().any(|id| id == space_id)
    }

    pub(crate) fn active_tab_history_identity(&self) -> Option<(&str, &str)> {
        self.tabs
            .iter()
            .find(|tab| tab.id == self.active_tab)
            .map(|tab| (tab.stable_id.as_str(), tab.title.as_str()))
    }

    pub(crate) fn history_visits(
        &self,
        space_id: &str,
        tab_id: Option<&str>,
        limit: usize,
    ) -> Option<Vec<Visit>> {
        let history = self.history.as_deref()?;
        let result = match tab_id {
            Some(id) => history.recent_for_tab(&self.profile_id, space_id, id, limit),
            None => history.recent(&self.profile_id, space_id, limit),
        };
        result
            .inspect_err(|error| crate::diagnostics::event(&format!("history.read.failed={error}")))
            .ok()
    }

    pub(crate) fn set_space_icon(&mut self, space_id: &str, icon: SpaceIcon) {
        self.set_space_appearance(
            space_id,
            SpaceAppearance {
                icon,
                ..self.appearance
            },
        );
    }

    pub(crate) fn set_space_theme(&mut self, space_id: &str, theme: SpaceTheme) {
        if self.set_space_appearance(
            space_id,
            SpaceAppearance {
                theme,
                ..self.appearance
            },
        ) {
            self.renderer.update_new_tab_theme(space_id, theme);
        }
    }

    pub(crate) fn space_appearance_save_failed(&self) -> bool {
        self.session_save_error == Some("space-appearance-save-failed")
    }

    fn set_space_appearance(&mut self, space_id: &str, appearance: SpaceAppearance) -> bool {
        if self.space_id != space_id || self.appearance == appearance {
            return false;
        }
        self.session_save_error = None;
        let previous = std::mem::replace(&mut self.appearance, appearance);
        if let Some(store) = &self.session_store
            && let Err(error) = store.write_now(|store| store.save(self.saved_session()))
        {
            self.appearance = previous;
            self.session_save_error = Some("space-appearance-save-failed");
            crate::diagnostics::event(&format!("space.appearance.save_failed={error}"));
            return false;
        }
        true
    }

    pub(crate) fn create_space(&mut self, window: &Window) {
        self.session_save_error = None;
        if self.space_order.len() >= 20 {
            return;
        }
        let Some(name) = (1..=20)
            .map(|number| format!("{} {number}", self.localization.text("space-name")))
            .find(|name| {
                self.spaces()
                    .iter()
                    .all(|(_, existing, _, _)| existing != name)
            })
        else {
            return;
        };
        let id = self.next_tab_id;
        let Some(next_tab_id) = id.checked_add(1) else {
            self.session_save_error = Some("space-create-save-failed");
            return;
        };
        let space_id = Uuid::new_v4().to_string();
        let space = SavedSpace {
            id: space_id.clone(),
            name,
            appearance: SpaceAppearance::for_new_space(self.space_order.len()),
            active_tab_id: id,
            tabs: vec![self.new_tab_record(id, None, None)],
            recently_closed: Vec::new(),
        };
        // A persistent CEF directory must have a Space ID that is already on disk.
        if let Some(store) = &self.session_store
            && let Err(error) = store
                .write_now(|store| store.save_new_space(self.saved_session(), &space, next_tab_id))
        {
            self.session_save_error = Some("space-create-save-failed");
            crate::diagnostics::event(&format!("space.create.save_failed={error}"));
            return;
        }
        self.next_tab_id = next_tab_id;
        self.space_order.push(space_id.clone());
        self.inactive_spaces.push(BrowserSpace::from(&space));
        self.space_picker_open = false;
        self.switch_space(&space_id, window);
        if self.space_id == space_id {
            self.focus_address();
            self.space_picker_open = true;
        } else {
            self.pending_space_focus = true;
            self.pending_space_picker = true;
        }
    }

    pub(crate) fn switch_space(&mut self, id: &str, window: &Window) {
        self.switch_space_to(id, window, false);
    }

    fn switch_space_to(&mut self, id: &str, window: &Window, close_active: bool) {
        if self.pending_space_id.as_deref() != Some(id)
            || self.pending_close_active_space != close_active
        {
            self.clear_pending_space_switch();
        }
        if id != self.space_id {
            self.pending_tab_id = None;
        }
        if self
            .pending_history_visit
            .as_ref()
            .is_some_and(|visit| visit.space_id != id)
        {
            self.pending_history_visit = None;
        }
        if id == self.space_id {
            return;
        }
        let Some(index) = self.inactive_spaces.iter().position(|space| space.id == id) else {
            return;
        };
        let target_tab = self.inactive_spaces[index].active_tab;
        let Some(tab_index) = self.inactive_spaces[index]
            .tabs
            .iter()
            .position(|tab| tab.id == target_tab)
        else {
            return;
        };
        if self.inactive_spaces[index].tabs[tab_index]
            .session
            .is_none()
        {
            let Ok(handle) = HasWindowHandle::window_handle(window) else {
                crate::diagnostics::event("space.switch.no_window_handle");
                return;
            };
            let url = self.inactive_spaces[index].tabs[tab_index]
                .restored_url
                .clone()
                .unwrap_or_else(|| {
                    new_tab::url(
                        &self.localization,
                        self.inactive_spaces[index].appearance.theme,
                    )
                });
            let Some(engine) = self.renderer.create_tab(
                handle.as_raw(),
                self.renderer_layout(window),
                id,
                target_tab,
                &url,
            ) else {
                self.pending_space_id = Some(id.to_owned());
                self.pending_close_active_space = close_active;
                return;
            };
            self.inactive_spaces[index].tabs[tab_index].session = Some(BrowserCore::new(engine));
        }
        let closed_space_id = close_active.then(|| self.space_id.clone());
        // Closing the old Space and selecting the replacement share one snapshot.
        if let Some(closed_id) = &closed_space_id
            && !self.save_space_removal(closed_id, Some(id))
        {
            self.clear_pending_space_switch();
            self.pending_history_visit = None;
            return;
        }
        if let Some(index) = self.tabs.iter().position(|tab| tab.id == self.active_tab) {
            self.store_active_tab_session(index);
        }
        let target = self.inactive_spaces.remove(index);
        self.inactive_spaces.insert(
            index,
            BrowserSpace {
                id: std::mem::replace(&mut self.space_id, target.id),
                name: std::mem::replace(&mut self.space_name, target.name),
                appearance: std::mem::replace(&mut self.appearance, target.appearance),
                active_tab: std::mem::replace(&mut self.active_tab, target.active_tab),
                tabs: std::mem::replace(&mut self.tabs, target.tabs),
                recently_closed: std::mem::replace(
                    &mut self.recently_closed,
                    target.recently_closed,
                ),
                tab_list_scroll: std::mem::replace(
                    &mut self.tab_list_scroll,
                    target.tab_list_scroll,
                ),
            },
        );
        *self.navigation_core.borrow_mut() = self.tabs[tab_index].session.take();
        if self.space_appearance_save_failed() {
            self.session_save_error = None;
        }
        self.show_active_tab();
        self.address_url = self.display_current_url();
        self.set_renderer_current_address();
        self.dismiss_address_editor();
        if let Some(index) = self.space_order.iter().position(|space_id| space_id == id) {
            self.space_scroll.scroll_to_item(index);
        }
        // A new space may wait for CEF's asynchronous request context before
        // its editor can be shown for the correct space.
        self.space_picker_open =
            self.pending_space_picker && self.pending_space_id.as_deref() == Some(id);
        self.clear_pending_space_switch();
        if let Some(closed_id) = closed_space_id {
            self.remove_inactive_space(&closed_id);
        } else {
            self.checkpoint_session("space.switch");
        }
        if let Some(visit) = self.pending_history_visit.take()
            && visit.space_id == self.space_id
        {
            self.open_history_target(&visit.url, visit.target, window);
        }
    }

    /// A history window keeps the Space it was opened for even if the user switches Spaces.
    pub(crate) fn navigate_history_visit(
        &mut self,
        space_id: &str,
        url: &str,
        target: HistoryTarget,
        window: &Window,
    ) -> bool {
        if !self.has_space(space_id) || !is_web_url(url) {
            return false;
        }
        if space_id == self.space_id {
            self.switch_space(space_id, window);
            self.open_history_target(url, target, window);
        } else {
            self.pending_history_visit = Some(PendingHistoryVisit {
                space_id: space_id.to_owned(),
                url: url.to_owned(),
                target,
            });
            self.switch_space(space_id, window);
        }
        true
    }

    fn open_history_target(&mut self, url: &str, target: HistoryTarget, window: &Window) {
        match target {
            HistoryTarget::CurrentTab => self.navigate_from_address(url, window),
            HistoryTarget::NewTab => self.create_tab_at(window, Some(url)),
        }
    }

    pub(crate) fn retry_pending_renderer(&mut self, window: &Window) -> bool {
        let Some(id) = self.pending_space_id.clone() else {
            let Some(tab_id) = self.pending_tab_id else {
                return false;
            };
            self.activate_tab(tab_id, window);
            return self.pending_tab_id.is_none();
        };
        let focus_address = self.pending_space_focus;
        // Only a retry carries the close intent from the original action.
        self.switch_space_to(&id, window, self.pending_close_active_space);
        if self.space_id != id {
            return self.pending_space_id.is_none();
        }
        if focus_address {
            self.focus_address();
        }
        true
    }

    fn update_space_storage_issue(&mut self) -> bool {
        let target = self.pending_space_id.as_deref().unwrap_or(&self.space_id);
        let issue = self
            .renderer
            .space_storage_unavailable(target)
            .then_some(target);
        if self.space_storage_issue.as_deref() == issue {
            return false;
        }
        crate::diagnostics::event(if issue.is_some() {
            "space.storage_notice.shown"
        } else {
            "space.storage_notice.cleared"
        });
        self.space_storage_issue = issue.map(str::to_owned);
        true
    }

    fn space_storage_issue_name(&self) -> Option<&str> {
        self.name_of_space(self.space_storage_issue.as_deref()?)
    }

    pub(crate) fn switch_space_relative(&mut self, direction: isize, window: &Window) {
        let selected = self.pending_space_id.as_deref().unwrap_or(&self.space_id);
        let Some(index) = self.space_order.iter().position(|id| id == selected) else {
            return;
        };
        let count = self.space_order.len() as isize;
        let next = (index as isize + direction).rem_euclid(count) as usize;
        let id = self.space_order[next].clone();
        self.switch_space(&id, window);
    }

    pub(crate) fn edit_space(&mut self, id: &str, window: &Window) {
        self.switch_space(id, window);
        if self.space_id == id {
            self.space_picker_open = true;
        } else if self.pending_space_id.as_deref() == Some(id) {
            self.pending_space_picker = true;
            self.space_picker_open = false;
        }
    }

    pub(crate) fn close_space(&mut self, id: &str, window: &Window) {
        self.session_save_error = None;
        if self.space_order.len() <= 1 {
            return;
        }
        if id == self.space_id {
            let Some(next) = self
                .space_order
                .iter()
                .find(|candidate| *candidate != id)
                .cloned()
            else {
                return;
            };
            self.switch_space_to(&next, window, true);
        } else if self.has_space(id) && self.save_space_removal(id, None) {
            self.remove_inactive_space(id);
        }
    }

    fn save_space_removal(&mut self, id: &str, next_active: Option<&str>) -> bool {
        let Some(store) = &self.session_store else {
            return true;
        };
        let mut session = self.saved_session();
        session.spaces.retain(|space| space.id != id);
        if let Some(active) = next_active {
            session.active_space_id = active.to_owned();
        }
        if let Err(error) = store.write_now(|store| store.save(session)) {
            self.session_save_error = Some("space-close-save-failed");
            crate::diagnostics::event(&format!("space.close.save_failed={error}"));
            return false;
        }
        true
    }

    fn remove_inactive_space(&mut self, id: &str) {
        let Some(index) = self.inactive_spaces.iter().position(|space| space.id == id) else {
            return;
        };
        let space = self.inactive_spaces.remove(index);
        if self.pending_space_id.as_deref() == Some(id) {
            self.clear_pending_space_switch();
            self.pending_history_visit = None;
        }
        for tab in space.tabs {
            self.renderer.close_tab(tab.id, id, &tab.stable_id, None);
            self.favicons.borrow_mut().remove(&tab.id);
        }
        self.renderer.release_space(id);
        self.space_order.retain(|space_id| space_id != id);
    }

    fn clear_pending_space_switch(&mut self) {
        self.pending_space_id = None;
        self.pending_space_focus = false;
        self.pending_space_picker = false;
        self.pending_close_active_space = false;
    }

    pub(crate) fn activate_tab(&mut self, tab_id: u64, window: &Window) {
        let Some(next_index) = self.tabs.iter().position(|tab| tab.id == tab_id) else {
            return;
        };
        let retrying = self.pending_tab_id.take() == Some(tab_id);
        if tab_id == self.active_tab {
            return;
        }
        if self.tabs[next_index].session.is_none() {
            if !retrying {
                crate::diagnostics::event("tab.restore.begin");
            }
            let Ok(handle) = HasWindowHandle::window_handle(window) else {
                crate::diagnostics::event("tab.restore.no_window_handle");
                self.pending_tab_id = Some(tab_id);
                return;
            };
            let initial_url = self.tabs[next_index]
                .restored_url
                .clone()
                .unwrap_or_else(|| new_tab::url(&self.localization, self.appearance.theme));
            let Some(engine) = self.renderer.create_tab(
                handle.as_raw(),
                self.renderer_layout(window),
                &self.space_id,
                tab_id,
                &initial_url,
            ) else {
                if !retrying {
                    crate::diagnostics::event("tab.restore.engine_pending");
                }
                self.pending_tab_id = Some(tab_id);
                return;
            };
            self.tabs[next_index].session = Some(BrowserCore::new(engine));
            crate::diagnostics::event("tab.restore.engine_ready");
        }
        let Some(current_index) = self.tabs.iter().position(|tab| tab.id == self.active_tab) else {
            return;
        };
        self.store_active_tab_session(current_index);
        let next = &mut self.tabs[next_index];
        *self.navigation_core.borrow_mut() = next.session.take();
        self.active_tab = tab_id;
        self.address_url = self.display_current_url();
        self.show_active_tab();
        self.set_renderer_current_address();
        self.dismiss_address_editor();
        self.checkpoint_session("tab.switch");
        crate::diagnostics::event("tab.activated");
    }

    fn store_active_tab_session(&mut self, index: usize) {
        let tab = &mut self.tabs[index];
        tab.session = self.navigation_core.borrow_mut().take();
        tab.last_active = Some(Instant::now());
    }

    fn active_renderer_stopped(&self) -> bool {
        self.tabs
            .iter()
            .find(|tab| tab.id == self.active_tab)
            .is_some_and(|tab| tab.renderer_stopped)
    }

    fn show_active_tab(&mut self) {
        self.renderer
            .activate_tab(self.active_tab, !self.active_renderer_stopped());
    }

    pub(crate) fn update_renderer_availability(&mut self, tab_id: u64, available: bool) -> bool {
        let Some(tab) = self
            .tabs
            .iter_mut()
            .chain(
                self.inactive_spaces
                    .iter_mut()
                    .flat_map(|space| &mut space.tabs),
            )
            .find(|tab| tab.id == tab_id)
        else {
            return false;
        };
        let stopped = !available;
        if tab.renderer_stopped == stopped {
            return false;
        }
        tab.renderer_stopped = stopped;
        let state = if available { "ready" } else { "stopped" };
        crate::diagnostics::event(&format!("tab.renderer.{state} id={tab_id}"));
        let active = tab_id == self.active_tab;
        if active {
            self.show_active_tab();
        }
        active
    }

    pub(crate) fn switch_tab_relative(&mut self, direction: isize, window: &Window) {
        let selected = self.pending_tab_id.unwrap_or(self.active_tab);
        let Some(index) = self.tabs.iter().position(|tab| tab.id == selected) else {
            return;
        };
        let count = self.tabs.len() as isize;
        let next = (index as isize + direction).rem_euclid(count) as usize;
        self.activate_tab(self.tabs[next].id, window);
    }

    pub(crate) fn activate_tab_number(&mut self, number: usize, window: &Window) {
        let Some(index) = number.checked_sub(1) else {
            return;
        };
        // Follow the sidebar order, where pinned tabs are grouped first.
        let mut tabs = self
            .tabs
            .iter()
            .filter(|tab| tab.pinned_url.is_some())
            .chain(self.tabs.iter().filter(|tab| tab.pinned_url.is_none()));
        let target = if number == 9 {
            tabs.next_back()
        } else {
            tabs.nth(index)
        };
        if let Some(tab) = target {
            self.activate_tab(tab.id, window);
        }
    }

    fn display_current_url(&self) -> String {
        match self.tab_page_url(self.active_tab) {
            Some(url) => address_display::format(&url, &self.localization.text("new-tab")),
            None => self.localization.text("address-placeholder"),
        }
    }

    fn set_renderer_current_address(&mut self) {
        let value = match self.tab_page_url(self.active_tab) {
            Some(url) if !address_display::is_blank(&url) => url,
            _ => String::new(),
        };
        self.set_renderer_address(&value);
    }

    pub(crate) fn update_active_tab_title(&mut self, title: String) -> bool {
        self.update_tab_title(self.active_tab, title)
    }

    pub(crate) fn update_tab_title(&mut self, tab_id: u64, title: String) -> bool {
        let title = bounded_title(&title);
        let tab = self
            .tabs
            .iter_mut()
            .chain(
                self.inactive_spaces
                    .iter_mut()
                    .flat_map(|space| space.tabs.iter_mut()),
            )
            .find(|tab| tab.id == tab_id);
        if let Some(tab) = tab
            && !title.trim().is_empty()
            && tab.title != title
        {
            tab.title = title;
            return true;
        }
        false
    }

    pub(crate) fn tab_identity(&self, tab_id: u64) -> Option<(&str, &str)> {
        if let Some(tab) = self.tabs.iter().find(|tab| tab.id == tab_id) {
            return Some((&self.space_id, &tab.stable_id));
        }
        self.inactive_spaces.iter().find_map(|space| {
            space
                .tabs
                .iter()
                .find(|tab| tab.id == tab_id)
                .map(|tab| (space.id.as_str(), tab.stable_id.as_str()))
        })
    }

    pub(crate) fn tab_page_url(&self, tab_id: u64) -> Option<String> {
        let tab = self.tabs.iter().find(|tab| tab.id == tab_id).or_else(|| {
            self.inactive_spaces
                .iter()
                .flat_map(|space| &space.tabs)
                .find(|tab| tab.id == tab_id)
        })?;
        self.page_url_for_tab(tab)
    }

    fn page_url_for_tab(&self, tab: &BrowserTab) -> Option<String> {
        self.live_page_url_for_tab(tab)
            .or_else(|| tab.restored_url.clone())
    }

    fn live_page_url_for_tab(&self, tab: &BrowserTab) -> Option<String> {
        if tab.id == self.active_tab {
            self.current_page_url()
        } else {
            tab.session
                .as_ref()
                .and_then(|session| session.snapshot().url)
        }
    }

    fn run_navigation_command(
        &mut self,
        command: impl FnOnce(
            &mut watra_core::BrowserCore<Box<dyn watra_engine_api::BrowserEngine>>,
        ) -> Result<(), watra_engine_api::BrowserEngineError>,
    ) {
        if let Some(core) = self.navigation_core.borrow_mut().as_mut()
            && let Err(error) = command(core)
        {
            crate::diagnostics::event("browser.command.failed");
            eprintln!("Browser command failed: {error}");
        }
    }

    pub(crate) fn current_page_url(&self) -> Option<String> {
        self.navigation_core
            .borrow()
            .as_ref()
            .and_then(|core| core.snapshot().url)
    }

    pub(crate) fn saved_session(&self) -> SavedSession {
        let save_space = |id: &str,
                          name: &str,
                          appearance: SpaceAppearance,
                          active_tab_id: u64,
                          tabs: &[BrowserTab],
                          recently_closed: &[SavedClosedTab]| SavedSpace {
            id: id.to_owned(),
            name: name.to_owned(),
            appearance,
            active_tab_id,
            tabs: tabs
                .iter()
                .map(|tab| SavedTab {
                    id: tab.stable_id.clone(),
                    runtime_id: tab.id,
                    title: tab.title.clone(),
                    url: match self.live_page_url_for_tab(tab) {
                        Some(url) => Some(url).filter(|url| is_web_url(url)),
                        // Restored and queued destinations have already passed URL validation.
                        None => tab.restored_url.clone(),
                    }
                    .or_else(|| tab.pinned_url.clone()),
                    pinned_url: tab.pinned_url.clone(),
                })
                .collect(),
            recently_closed: recently_closed.to_vec(),
        };
        let spaces = self
            .space_order
            .iter()
            .filter_map(|id| {
                if id == &self.space_id {
                    Some(save_space(
                        id,
                        &self.space_name,
                        self.appearance,
                        self.active_tab,
                        &self.tabs,
                        &self.recently_closed,
                    ))
                } else {
                    self.inactive_spaces
                        .iter()
                        .find(|space| &space.id == id)
                        .map(|space| {
                            save_space(
                                &space.id,
                                &space.name,
                                space.appearance,
                                space.active_tab,
                                &space.tabs,
                                &space.recently_closed,
                            )
                        })
                }
            })
            .collect();
        SavedSession {
            version: 1,
            profile_id: self.profile_id.clone(),
            sidebar_open: self.sidebar_open,
            sidebar_width: self.sidebar_width.round() as u16,
            new_tabs_first: self.new_tabs_first,
            automatic_picture_in_picture: self.automatic_picture_in_picture,
            active_space_id: self.space_id.clone(),
            spaces,
            next_tab_id: self.next_tab_id,
        }
    }

    fn checkpoint_session(&self, action: &str) {
        if let Some(store) = &self.session_store
            && let Err(error) = store.write_now(|store| store.checkpoint(self.saved_session()))
        {
            crate::diagnostics::event(&format!("{action}.save_failed={error}"));
        }
    }

    pub(crate) fn checkpoint_cookies(&self) {
        self.renderer.checkpoint_cookies();
    }
}

pub(super) fn maximum_sidebar_width(available_width: f32) -> f32 {
    (available_width - 320.).clamp(f32::from(MIN_SIDEBAR_WIDTH), f32::from(MAX_SIDEBAR_WIDTH))
}

impl Render for BrowserShell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let viewport_width = f32::from(window.viewport_size().width);
        let sidebar_width = self.visible_sidebar_width(viewport_width);
        let layout = crate::address_layout::ChromeLayout::new(viewport_width, sidebar_width);
        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(self.appearance.theme.background()))
            .text_size(px(15.))
            .text_color(rgb(chrome::TEXT))
            .child(toolbar::render(self, layout, cx))
            .child(sidebar::render(self, sidebar_width, viewport_width, cx))
    }
}

#[cfg(test)]
mod tests {
    use super::bounded_title;
    use watra_engine_api::MAX_PAGE_TITLE_CHARS;

    #[test]
    fn page_title_limit_keeps_unicode_characters_intact() {
        let title = "🔥".repeat(MAX_PAGE_TITLE_CHARS + 1);
        let bounded = bounded_title(&title);
        assert_eq!(bounded.chars().count(), MAX_PAGE_TITLE_CHARS);
        assert_eq!(bounded, "🔥".repeat(MAX_PAGE_TITLE_CHARS));
    }
}
