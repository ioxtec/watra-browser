mod address_bar;
mod address_display;
mod background_tabs;
mod chrome;
mod content_blocking;
pub(crate) mod new_tab;
mod page_link;
pub(crate) mod peek;
mod pinned_tabs;
mod sidebar;
#[cfg(target_os = "macos")]
#[path = "platform/macos/sidebar_tracking.rs"]
mod sidebar_tracking;
mod site_data;
mod spaces;
mod split_view;
mod tab_closing;
mod tab_groups;
mod tab_hover;
mod tab_order;
mod tab_strip;
mod tab_suspension;
mod tab_switcher;
mod toolbar;
mod windows;

pub(crate) use page_link::LinkFormat;

#[cfg(target_os = "macos")]
pub(crate) use sidebar_tracking::{spawn as start_pointer_tracking, sync_page};
use tab_closing::TabRestore;
pub(crate) use tab_order::TabMoveDirection;

use crate::{
    address_layout::{ChromeLayout, ToolbarLayout},
    address_suggestions::{AddressAction, AddressCandidate, TabTarget},
    bookmarks::{BookmarkBar, BookmarkStore},
    browser_session::NavigationCore,
    chrome_theme::{ChromePalette, ChromeTone, ColorScheme},
    content_blocking::SiteExceptions,
    history::{HistoryStore, Removal, Visit},
    localization::Localization,
    motion::Transition,
    renderer_host::{InitialPage, RendererHost, RendererLayout, TerminalPresentation},
    session_store::{
        MAX_SIDEBAR_WIDTH, MAX_TABS_PER_SPACE, MIN_SIDEBAR_WIDTH, SavedClosedTab, SavedSession,
        SavedSpace, SavedTab, SavedTabGroup, ScrollPosition, SessionPersistence, is_private_space,
        private_space_id,
    },
    space_appearance::{
        CustomSpaceIcon, RgbColor, SpaceAppearance, SpaceBackground, SpaceIcon, SpaceTheme,
    },
    split_view::SplitView,
};
use gpui::{prelude::*, *};
use raw_window_handle::HasWindowHandle;
use std::{
    cell::{Cell, RefCell},
    cmp::Reverse,
    collections::HashMap,
    num::NonZeroU32,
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
    title_url: Option<String>,
    restored_url: Option<String>,
    group_id: Option<String>,
    restored_scroll: Option<ScrollPosition>,
    restored_pdf_page: Option<NonZeroU32>,
    pub(crate) pinned_url: Option<String>,
    session: Option<BrowserSession>,
    last_active: Option<Instant>,
    next_suspension_check: Option<Instant>,
    renderer_stopped: bool,
    pub(crate) audio_muted: bool,
}

struct BrowserSpace {
    id: String,
    name: String,
    appearance: SpaceAppearance,
    ad_block_exceptions: SiteExceptions,
    active_tab: u64,
    split_view: Option<SplitView>,
    tabs: Vec<BrowserTab>,
    recently_closed: Vec<SavedClosedTab>,
    tab_groups: Vec<SavedTabGroup>,
    archived_tabs: Vec<SavedClosedTab>,
    tab_list_scroll: sidebar::TabListScroll,
}

impl From<&SavedSpace> for BrowserSpace {
    fn from(saved: &SavedSpace) -> Self {
        Self {
            id: saved.id.clone(),
            name: saved.name.clone(),
            appearance: saved.appearance,
            ad_block_exceptions: saved.ad_block_exceptions.clone(),
            active_tab: saved.active_tab_id,
            split_view: saved.split_view,
            tabs: saved.tabs.iter().map(BrowserTab::from).collect(),
            recently_closed: saved.recently_closed.clone(),
            tab_groups: saved.tab_groups.clone(),
            archived_tabs: saved.archived_tabs.clone(),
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
            title_url: saved.url.clone(),
            restored_url: saved.url.clone(),
            group_id: saved.group_id.clone(),
            restored_scroll: saved.scroll_position,
            restored_pdf_page: saved.pdf_page,
            pinned_url: saved.pinned_url.clone(),
            session: None,
            last_active: None,
            next_suspension_check: None,
            renderer_stopped: false,
            audio_muted: false,
        }
    }
}

impl BrowserTab {
    fn set_title(&mut self, title: String, url: Option<&str>) -> bool {
        self.title_url = url.map(str::to_owned);
        if self.title == title {
            return false;
        }
        self.title = title;
        true
    }

    fn set_location_title(&mut self, url: &str, title: String) {
        // The renderer can report a page title before the address bar observes the URL.
        let matches_page_title = self
            .title_url
            .as_deref()
            .is_some_and(|title_url| title_url.split('#').next() == url.split('#').next());
        if !matches_page_title {
            self.set_title(title, None);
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
    pub(crate) bookmarks: Option<Rc<BookmarkStore>>,
}

#[derive(Clone, Copy)]
pub(crate) enum SpaceNavigationTarget {
    CurrentTab,
    NewTab,
}

struct PendingSpaceNavigation {
    space_id: String,
    url: String,
    target: SpaceNavigationTarget,
}

pub(crate) struct BrowserShell {
    pub(crate) main_frame: Option<crate::session_store::WindowFrame>,
    pending_window: Option<crate::session_store::SavedTabWindow>,
    site_data: site_data::SiteData,
    renderer: Box<dyn RendererHost>,
    pub(crate) update_available: bool,
    sidebar_open: bool,
    media_panel: sidebar::MediaPanel,
    sidebar_width: f32,
    new_tabs_first: bool,
    tab_suspension: bool,
    top_tabs: bool,
    tab_strip: tab_strip::TabStrip,
    focus_mode: bool,
    automatic_picture_in_picture: bool,
    translucent_chrome: bool,
    search_engine: crate::address_input::SearchEngine,
    color_scheme: ColorScheme,
    page_darkening: crate::page_darkening::PageDarkening,
    chrome_tone: ChromeTone,
    translucent_menus: bool,
    roomy_tabs: bool,
    large_tab_labels: bool,
    toolbar_layout: ToolbarLayout,
    chrome_backdrop: crate::window_chrome::ChromeBackdrop,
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
    archive_open: bool,
    recently_closed: Vec<SavedClosedTab>,
    tab_groups: Vec<SavedTabGroup>,
    archived_tabs: Vec<SavedClosedTab>,
    pub(crate) active_tab: u64,
    peek: Option<peek::Peek>,
    split_view: Option<SplitView>,
    split_drag_origin: Option<SplitView>,
    tab_switcher: Option<tab_switcher::TabSwitcher>,
    next_tab_id: u64,
    profile_id: String,
    history: Option<Rc<HistoryStore>>,
    bookmark_bar: BookmarkBar,
    session_store: Option<Arc<SessionPersistence>>,
    session_save_error: Option<&'static str>,
    session_checkpoint_failed: bool,
    space_id: String,
    space_name: String,
    appearance: SpaceAppearance,
    ad_block_exceptions: SiteExceptions,
    space_picker_open: bool,
    tab_group_menu: Option<sidebar::GroupMenu>,
    tab_hover: tab_hover::Hover,
    inactive_spaces: Vec<BrowserSpace>,
    space_order: Vec<String>,
    space_scroll: ScrollHandle,
    tab_list_scroll: sidebar::TabListScroll,
    pending_space_id: Option<String>,
    space_storage_issue: Option<String>,
    pending_tab_id: Option<u64>,
    pending_space_navigation: Option<PendingSpaceNavigation>,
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
            bookmarks,
        } = profile;
        let space = saved.active_space();
        let restored_url = space
            .tabs
            .iter()
            .find(|tab| tab.runtime_id == space.active_tab_id)
            .and_then(|tab| tab.url.as_deref());
        let large_tab_labels = saved.large_tab_labels();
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
        renderer.set_page_darkening(&saved.page_darkening);
        for space in &saved.spaces {
            if !space.ad_block_exceptions.is_empty() {
                renderer.set_ad_block_exceptions(&space.id, &space.ad_block_exceptions);
            }
        }
        Self {
            renderer,
            update_available: false,
            sidebar_open: saved.sidebar_open,
            media_panel: Default::default(),
            sidebar_width: f32::from(
                saved
                    .sidebar_width
                    .clamp(MIN_SIDEBAR_WIDTH, MAX_SIDEBAR_WIDTH),
            ),
            main_frame: saved.main_frame,
            pending_window: saved.valid_tab_window(),
            new_tabs_first: saved.new_tabs_first,
            tab_suspension: saved.tab_suspension,
            top_tabs: saved.top_tabs,
            tab_strip: tab_strip::TabStrip::default(),
            focus_mode: false,
            automatic_picture_in_picture: saved.automatic_picture_in_picture,
            translucent_chrome: saved.translucent_chrome,
            search_engine: saved.search_engine,
            color_scheme: saved.color_scheme,
            page_darkening: saved.page_darkening.clone(),
            chrome_tone: ChromeTone::default(),
            translucent_menus: saved.translucent_menus,
            roomy_tabs: saved.roomy_tabs,
            large_tab_labels,
            toolbar_layout: saved.toolbar_layout,
            chrome_backdrop: Default::default(),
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
            tab_groups: space.tab_groups.clone(),
            archived_tabs: space.archived_tabs.clone(),
            archive_open: false,
            active_tab: space.active_tab_id,
            peek: None,
            split_view: space.split_view,
            split_drag_origin: None,
            tab_switcher: None,
            next_tab_id: saved.next_tab_id,
            site_data: Default::default(),
            profile_id: saved.profile_id.clone(),
            history,
            bookmark_bar: BookmarkBar::new(bookmarks, &space.id),
            session_store,
            session_save_error: None,
            session_checkpoint_failed: false,
            space_id: space.id.clone(),
            space_name: space.name.clone(),
            appearance: space.appearance,
            ad_block_exceptions: space.ad_block_exceptions.clone(),
            space_picker_open: false,
            tab_group_menu: None,
            tab_hover: tab_hover::Hover::default(),
            inactive_spaces,
            space_order,
            space_scroll,
            tab_list_scroll: sidebar::TabListScroll::default(),
            pending_space_id: None,
            space_storage_issue: None,
            pending_tab_id: None,
            pending_space_navigation: None,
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
        self.dismiss_peek();
        self.dismiss_tab_switcher();
        self.request_address_focus(false);
    }

    pub(crate) fn focus_tab_search(&mut self) {
        self.dismiss_peek();
        self.dismiss_tab_switcher();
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
        self.dismiss_peek();
        self.dismiss_tab_switcher();
        if self.active_renderer_stopped() {
            return;
        }
        let Ok(handle) = HasWindowHandle::window_handle(window) else {
            return;
        };
        self.dismiss_address_editor();
        let page_top = self.page_top();
        self.renderer.focus_find(handle.as_raw(), page_top);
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
            self.tab_group_menu = None;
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
        if self.focus_mode {
            return 0.;
        }
        (self.sidebar_full_width(viewport_width) * self.sidebar_progress).round()
    }

    fn show_top_tabs(&self) -> bool {
        self.top_tabs && !self.focus_mode
    }

    pub(crate) fn toggle_focus_mode(&mut self, window: &Window) {
        self.focus_mode = !self.focus_mode;
        self.resizing_sidebar = false;
        self.divider_hovered = false;
        self.set_address_hovered(false);
        self.dismiss_address_editor();
        self.sync_renderer_layout(window);
    }

    fn navigation_state(&self) -> Option<watra_engine_api::BrowserSnapshot> {
        self.navigation_core
            .borrow()
            .as_ref()
            .map(BrowserCore::snapshot)
    }

    pub(crate) fn detach_sessions_for_shutdown(&mut self) {
        self.peek.take();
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
            && let Some(tab) = self.tabs.iter().find(|tab| tab.id == self.active_tab)
            && let Some(engine) = self.renderer.initialize(
                handle.as_raw(),
                layout,
                &self.space_id,
                self.active_tab,
                InitialPage {
                    url: &tab.restored_url.clone().unwrap_or_else(|| {
                        new_tab::url(
                            &self.localization,
                            self.appearance.background(),
                            self.is_private(),
                        )
                    }),
                    scroll_position: tab.restored_scroll,
                    pdf_page: tab.restored_pdf_page,
                },
                &self.address_editor_url,
            )
        {
            *self.navigation_core.borrow_mut() = Some(watra_core::BrowserCore::new(engine));
            self.show_active_tab();
        }
        self.prepare_split_partner(window);
        self.restore_tab_window(window);
        self.renderer.sync_layout(handle.as_raw(), layout);
    }

    pub(crate) fn sync_renderer_layout(&mut self, window: &Window) {
        let Ok(handle) = HasWindowHandle::window_handle(window) else {
            return;
        };
        self.renderer
            .sync_layout(handle.as_raw(), self.renderer_layout(window));
    }

    pub(crate) fn toggle_bookmark_bar(&mut self, window: &Window) {
        if self.is_private() {
            return;
        }
        if let Err(message) = self.bookmark_bar.toggle(&self.space_id) {
            self.session_save_error = Some(message);
            return;
        }
        if matches!(
            self.session_save_error,
            Some("bookmarks-unavailable" | "bookmarks-write-failed")
        ) {
            self.session_save_error = None;
        }
        self.sync_renderer_layout(window);
    }

    pub(crate) fn refresh_bookmark_bar(&mut self, space: &str, window: &Window) {
        if self.space_id == space && self.bookmark_bar.visible() {
            self.bookmark_bar.reload(space);
            self.sync_renderer_layout(window);
        }
    }

    fn show_bookmark_bar(&self) -> bool {
        !self.focus_mode && self.bookmark_bar.visible()
    }

    pub(crate) fn page_top(&self) -> f32 {
        crate::address_layout::page_top(self.show_top_tabs(), self.show_bookmark_bar())
    }

    fn show_toolbar_space_switcher(&self) -> bool {
        !self.focus_mode && !self.sidebar_open && self.space_order.len() > 1
    }

    fn chrome_layout(&self, width: f32, sidebar_width: f32) -> ChromeLayout {
        ChromeLayout::new(
            width,
            sidebar_width,
            self.show_toolbar_space_switcher(),
            self.toolbar_layout,
        )
    }

    fn renderer_layout(&self, window: &Window) -> RendererLayout {
        RendererLayout {
            viewport_width: f32::from(window.viewport_size().width),
            viewport_height: f32::from(window.viewport_size().height),
            page_top: self.page_top(),
            sidebar_width: self.visible_sidebar_width(f32::from(window.viewport_size().width)),
            split_view: self.split_view,
            show_space_switcher: self.show_toolbar_space_switcher(),
            chrome_tone: self.chrome_tone,
            toolbar_layout: self.toolbar_layout,
        }
    }

    fn address_candidates(&self) -> Vec<AddressCandidate> {
        if self.is_private() {
            return Vec::new();
        }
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
        candidates
    }

    pub(crate) fn focus_renderer_address(&self) {
        self.renderer
            .focus_address(self.address_candidates(), self.address_tabs_only);
    }

    pub(crate) fn remove_history(
        &mut self,
        space: &str,
        tab: Option<&str>,
        removal: Removal<'_>,
    ) -> bool {
        let Some(store) = self.history.as_ref().filter(|_| self.has_space(space)) else {
            return false;
        };
        if let Err(error) = store.remove(&self.profile_id, space, tab, removal) {
            crate::diagnostics::event(&format!("history.remove.failed={error}"));
            return false;
        }
        self.invalidate_site_list(space);
        if space == self.space_id && self.address_editing.get() && !self.address_tabs_only {
            self.renderer
                .refresh_address_candidates(self.address_candidates());
        }
        true
    }

    pub(crate) fn set_renderer_address(&mut self, url: &str) {
        self.address_editor_url = url.to_owned();
        self.renderer.set_address(url);
    }

    pub(crate) fn begin_window_drag(&self, window: &Window, cx: &mut App) {
        self.renderer.begin_window_drag(window, cx);
    }

    pub(crate) fn go_back(&mut self) {
        if self.dismiss_peek() {
            return;
        }
        self.run_navigation_command(|core| core.go_back());
    }

    pub(crate) fn go_forward(&mut self) {
        if self.dismiss_peek() {
            return;
        }
        self.run_navigation_command(|core| core.go_forward());
    }

    pub(crate) fn reload(&mut self) {
        if self.dismiss_peek() {
            return;
        }
        self.run_navigation_command(|core| {
            if core.snapshot().is_loading {
                core.stop()
            } else {
                core.reload()
            }
        });
    }

    pub(crate) fn zoom_page(&self, command: crate::renderer_host::PageZoom) {
        self.renderer.zoom_page(command);
    }

    pub(crate) fn reload_page(&mut self) {
        self.run_navigation_command(BrowserCore::reload);
    }

    pub(crate) fn navigate_to(&mut self, url: &str) {
        self.dismiss_peek();
        self.dismiss_tab_switcher();
        if let Ok(request) = watra_engine_api::NavigationRequest::new(url) {
            self.run_navigation_command(|core| core.navigate(request));
        }
    }

    pub(crate) fn toggle_terminal_view(&self, presentation: TerminalPresentation) {
        let mode = if self.renderer.terminal_view(self.active_tab) == Some(presentation) {
            TerminalPresentation::Page
        } else {
            presentation
        };
        self.renderer.set_terminal_view(self.active_tab, mode);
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

    pub(crate) fn toggle_picture_in_picture(&mut self, window: &Window) {
        if self.peek.is_some() {
            return;
        }
        self.activate_focused_split_pane(window);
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
            group_id: closed.and_then(|tab| tab.group_id.clone()),
            scroll_position: None,
            pdf_page: None,
        }
    }

    fn open_tab(&mut self, window: &Window, url: Option<&str>, restore: Option<TabRestore>) {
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
        let closed = match restore {
            Some(TabRestore::RecentlyClosed(index)) => self.recently_closed.get(index),
            Some(TabRestore::Archived(index)) => self.archived_tabs.get(index),
            None => None,
        };
        if restore.is_some() && closed.is_none() {
            return;
        }
        let restored_url = closed.map(|tab| tab.url.clone());
        let url = restored_url.as_deref().or(url);
        let tab = self.new_tab_record(id, url, closed);
        let expanded_group = tab.group_id.as_ref().and_then(|id| {
            self.tab_groups
                .iter()
                .position(|group| &group.id == id && group.collapsed)
        });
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
            space.split_view = None;
            if let Some(title) = &previous_title {
                space.tabs[current_index].title.clone_from(title);
            }
            space.tabs.insert(insertion_index, tab.clone());
            match restore {
                Some(TabRestore::RecentlyClosed(index)) => {
                    space.recently_closed.remove(index);
                }
                Some(TabRestore::Archived(index)) => {
                    space.archived_tabs.remove(index);
                }
                None => {}
            }
            if let Some(index) = expanded_group {
                space.tab_groups[index].collapsed = false;
            }
            if let Err(error) = store.write_now(|store| store.save(session)) {
                self.session_save_error = Some("tab-open-save-failed");
                crate::diagnostics::event(&format!("tab.open.save_failed={error}"));
                return;
            }
        }

        self.dismiss_peek();
        self.dismiss_tab_switcher();
        self.pending_tab_id = None;
        self.store_active_tab_session(current_index);
        if let Some(title) = previous_title {
            self.tabs[current_index].title = title;
        }
        self.next_tab_id = next_tab_id;
        self.tabs.insert(insertion_index, BrowserTab::from(&tab));
        match restore {
            Some(TabRestore::RecentlyClosed(index)) => {
                self.recently_closed.remove(index);
            }
            Some(TabRestore::Archived(index)) => {
                self.archived_tabs.remove(index);
                self.archive_open = !self.archived_tabs.is_empty();
            }
            None => {}
        }
        if let Some(index) = expanded_group {
            self.tab_groups[index].collapsed = false;
        }
        self.active_tab = id;
        self.split_view = None;
        self.split_drag_origin = None;
        let address_was_editing = self.address_editing.get();
        self.dismiss_address_editor();
        self.initialize_renderer(window);
        if self.navigation_core.borrow().is_none() {
            // Hide the previous page while retrying browser creation for the selected tab.
            self.show_active_tab();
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

    pub(crate) fn site_permissions(&self) -> Option<Vec<crate::renderer_host::SitePermission>> {
        self.renderer.site_permissions(&self.space_id)
    }

    pub(crate) fn reset_permission(
        &self,
        space: &str,
        row: &crate::renderer_host::SitePermission,
    ) -> bool {
        self.space_id == space && self.renderer.reset_permission(space, row)
    }

    pub(crate) fn switching_space(&self) -> bool {
        self.pending_space_id.is_some()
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
        if space_id == self.space_id && self.space_icon_invalid() {
            self.session_save_error = None;
        }
        self.set_space_appearance(
            space_id,
            SpaceAppearance {
                icon,
                custom_icon: None,
                ..self.appearance
            },
        );
    }

    pub(crate) fn set_custom_space_icon(&mut self, space_id: &str, value: &str) {
        if space_id != self.space_id {
            return;
        }
        let Some(icon) = CustomSpaceIcon::parse(value) else {
            self.session_save_error = Some("space-icon-invalid");
            return;
        };
        self.session_save_error = None;
        self.set_space_appearance(
            space_id,
            SpaceAppearance {
                custom_icon: Some(icon),
                ..self.appearance
            },
        );
    }

    pub(crate) fn space_icon_invalid(&self) -> bool {
        self.session_save_error == Some("space-icon-invalid")
    }

    pub(crate) fn set_space_theme(&mut self, space_id: &str, theme: SpaceTheme) {
        if space_id == self.space_id && self.space_background_invalid() {
            self.session_save_error = None;
        }
        if self.set_space_appearance(
            space_id,
            SpaceAppearance {
                theme,
                custom_background: None,
                ..self.appearance
            },
        ) {
            self.renderer
                .update_new_tab_background(space_id, self.appearance.background());
        }
    }

    pub(crate) fn set_space_background(&mut self, space_id: &str, value: &str) {
        if space_id != self.space_id {
            return;
        }
        let Some(background) = SpaceBackground::parse(value) else {
            self.session_save_error = Some("space-background-invalid");
            return;
        };
        self.session_save_error = None;
        if self.set_space_appearance(
            space_id,
            SpaceAppearance {
                custom_background: Some(background),
                ..self.appearance
            },
        ) {
            self.renderer
                .update_new_tab_background(space_id, self.appearance.background());
        }
    }

    pub(crate) fn space_background_invalid(&self) -> bool {
        self.session_save_error == Some("space-background-invalid")
    }

    pub(crate) fn set_space_accent(&mut self, space_id: &str, value: Option<&str>) {
        if space_id != self.space_id {
            return;
        }
        let custom_accent = match value {
            Some(value) => {
                let Some(color) = RgbColor::parse(value) else {
                    self.session_save_error = Some("space-accent-invalid");
                    return;
                };
                Some(color)
            }
            None => None,
        };
        self.session_save_error = None;
        self.set_space_appearance(
            space_id,
            SpaceAppearance {
                custom_accent,
                ..self.appearance
            },
        );
    }

    pub(crate) fn space_accent_invalid(&self) -> bool {
        self.session_save_error == Some("space-accent-invalid")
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

    pub(crate) fn is_private(&self) -> bool {
        is_private_space(&self.space_id)
    }

    pub(crate) fn create_space(&mut self, window: &Window) {
        self.create_space_with_mode(window, false);
    }

    pub(crate) fn create_private_space(&mut self, window: &Window) {
        self.create_space_with_mode(window, true);
    }

    fn create_space_with_mode(&mut self, window: &Window, private: bool) {
        self.session_save_error = None;
        if self.space_order.len() >= 20 {
            return;
        }
        let label = self.localization.text(if private {
            "private-space"
        } else {
            "space-name"
        });
        let Some(name) = (1..=20)
            .map(|number| format!("{label} {number}"))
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
        let space_id = if private {
            private_space_id()
        } else {
            Uuid::new_v4().to_string()
        };
        let mut appearance = SpaceAppearance::for_new_space(self.space_order.len());
        if private {
            appearance.icon = SpaceIcon::Moon;
            appearance.theme = SpaceTheme::Lavender;
        }
        let space = SavedSpace {
            id: space_id.clone(),
            name,
            appearance,
            ad_block_exceptions: Default::default(),
            active_tab_id: id,
            split_view: None,
            tabs: vec![self.new_tab_record(id, None, None)],
            recently_closed: Vec::new(),
            tab_groups: Vec::new(),
            archived_tabs: Vec::new(),
        };
        // A persistent CEF directory must have a Space ID that is already on disk.
        if !private
            && let Some(store) = &self.session_store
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
            if !private {
                self.focus_address();
            }
            self.space_picker_open = !private;
        } else {
            self.pending_space_focus = !private;
            self.pending_space_picker = !private;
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
            self.pending_window = None;
            self.renderer.dock_tab();
            self.tab_group_menu = None;
            self.pending_tab_id = None;
        }
        if self
            .pending_space_navigation
            .as_ref()
            .is_some_and(|visit| visit.space_id != id)
        {
            self.pending_space_navigation = None;
        }
        if id == self.space_id {
            return;
        }
        let Some(index) = self.inactive_spaces.iter().position(|space| space.id == id) else {
            return;
        };
        self.dismiss_peek();
        self.dismiss_tab_switcher();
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
                        self.inactive_spaces[index].appearance.background(),
                        is_private_space(id),
                    )
                });
            let Some(engine) = self.renderer.create_tab(
                handle.as_raw(),
                self.renderer_layout(window),
                id,
                target_tab,
                InitialPage {
                    url: &url,
                    scroll_position: self.inactive_spaces[index].tabs[tab_index].restored_scroll,
                    pdf_page: self.inactive_spaces[index].tabs[tab_index].restored_pdf_page,
                },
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
            self.pending_space_navigation = None;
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
                ad_block_exceptions: std::mem::replace(
                    &mut self.ad_block_exceptions,
                    target.ad_block_exceptions,
                ),
                active_tab: std::mem::replace(&mut self.active_tab, target.active_tab),
                split_view: std::mem::replace(&mut self.split_view, target.split_view),
                tabs: std::mem::replace(&mut self.tabs, target.tabs),
                recently_closed: std::mem::replace(
                    &mut self.recently_closed,
                    target.recently_closed,
                ),
                tab_groups: std::mem::replace(&mut self.tab_groups, target.tab_groups),
                archived_tabs: std::mem::replace(&mut self.archived_tabs, target.archived_tabs),
                tab_list_scroll: std::mem::replace(
                    &mut self.tab_list_scroll,
                    target.tab_list_scroll,
                ),
            },
        );
        self.split_drag_origin = None;
        self.archive_open = false;
        *self.navigation_core.borrow_mut() = self.tabs[tab_index].session.take();
        if self.space_appearance_save_failed() {
            self.session_save_error = None;
        }
        self.bookmark_bar.change_space(id);
        self.show_active_tab();
        self.address_url = self.display_current_url();
        self.set_renderer_current_address();
        self.dismiss_address_editor();
        self.sync_renderer_layout(window);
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
        if let Some(visit) = self.pending_space_navigation.take()
            && visit.space_id == self.space_id
        {
            self.open_space_navigation_target(&visit.url, visit.target, window);
        }
    }

    /// Auxiliary windows keep their source Space even after the active Space changes.
    pub(crate) fn navigate_in_space(
        &mut self,
        space_id: &str,
        url: &str,
        target: SpaceNavigationTarget,
        window: &Window,
    ) -> bool {
        if !self.has_space(space_id) || !is_web_url(url) {
            return false;
        }
        if space_id == self.space_id {
            self.switch_space(space_id, window);
            self.open_space_navigation_target(url, target, window);
        } else {
            self.pending_space_navigation = Some(PendingSpaceNavigation {
                space_id: space_id.to_owned(),
                url: url.to_owned(),
                target,
            });
            self.switch_space(space_id, window);
        }
        true
    }

    fn open_space_navigation_target(
        &mut self,
        url: &str,
        target: SpaceNavigationTarget,
        window: &Window,
    ) {
        match target {
            SpaceNavigationTarget::CurrentTab => self.navigate_from_address(url, window),
            SpaceNavigationTarget::NewTab => self.create_tab_at(window, Some(url)),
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

    fn can_close_space(&self, id: &str) -> bool {
        self.space_order
            .iter()
            .any(|other| other != id && !is_private_space(other))
    }

    pub(crate) fn close_space(&mut self, id: &str, window: &Window) {
        self.session_save_error = None;
        if !self.can_close_space(id) {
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
            self.pending_space_navigation = None;
        }
        for tab in space.tabs {
            self.renderer.close_tab(tab.id, id, &tab.stable_id, None);
            self.favicons.borrow_mut().remove(&tab.id);
        }
        self.release_site_data(id);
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
        self.dismiss_peek();
        self.dismiss_tab_switcher();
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
                .unwrap_or_else(|| {
                    new_tab::url(
                        &self.localization,
                        self.appearance.background(),
                        self.is_private(),
                    )
                });
            let Some(engine) = self.renderer.create_tab(
                handle.as_raw(),
                self.renderer_layout(window),
                &self.space_id,
                tab_id,
                InitialPage {
                    url: &initial_url,
                    scroll_position: self.tabs[next_index].restored_scroll,
                    pdf_page: self.tabs[next_index].restored_pdf_page,
                },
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
        if self
            .split_view
            .is_some_and(|split| split.other(tab_id).is_none())
        {
            self.split_view = None;
            self.split_drag_origin = None;
        }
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
        let second_pane = self
            .split_view
            .and_then(|split| split.other(self.active_tab))
            .and_then(|id| self.tabs.iter().find(|tab| tab.id == id))
            .map(|tab| (tab.id, !tab.renderer_stopped && self.tab_switcher.is_none()));
        self.renderer.activate_tab(
            self.active_tab,
            self.tab_switcher.is_none() && !self.active_renderer_stopped(),
            second_pane,
        );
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
        let visible = tab_id == self.active_tab
            || self
                .split_view
                .is_some_and(|split| split.other(tab_id).is_some());
        if visible {
            self.show_active_tab();
        }
        visible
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

    pub(crate) fn update_active_tab_location_title(&mut self, url: &str, title: String) {
        if let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == self.active_tab) {
            tab.set_location_title(url, title);
        }
    }

    pub(crate) fn update_tab_title(&mut self, tab_id: u64, url: &str, title: String) -> bool {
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
        {
            return tab.set_title(title, Some(url));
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
        let save_space =
            |id: &str,
             name: &str,
             appearance: SpaceAppearance,
             active_tab_id: u64,
             split_view: Option<SplitView>,
             tabs: &[BrowserTab],
             recently_closed: &[SavedClosedTab],
             tab_groups: &[SavedTabGroup],
             archived_tabs: &[SavedClosedTab],
             ad_block_exceptions: &SiteExceptions| SavedSpace {
                id: id.to_owned(),
                name: name.to_owned(),
                appearance,
                active_tab_id,
                split_view,
                tabs: tabs
                    .iter()
                    .map(|tab| {
                        let url = match self.live_page_url_for_tab(tab) {
                            Some(url) => Some(url).filter(|url| is_web_url(url)),
                            // Restored and queued destinations have already passed URL validation.
                            None => tab.restored_url.clone(),
                        }
                        .or_else(|| tab.pinned_url.clone());
                        let (scroll_position, pdf_page) =
                            url.as_deref().map_or((None, None), |url| {
                                let restored = tab.restored_url.as_deref() == Some(url);
                                (
                                    self.renderer.scroll_position(
                                        tab.id,
                                        url,
                                        tab.restored_scroll.filter(|_| restored),
                                    ),
                                    self.renderer.pdf_position(
                                        tab.id,
                                        url,
                                        tab.restored_pdf_page.filter(|_| restored),
                                    ),
                                )
                            });
                        SavedTab {
                            id: tab.stable_id.clone(),
                            runtime_id: tab.id,
                            title: tab.title.clone(),
                            url,
                            pinned_url: tab.pinned_url.clone(),
                            group_id: tab.group_id.clone(),
                            scroll_position,
                            pdf_page,
                        }
                    })
                    .collect(),
                recently_closed: recently_closed.to_vec(),
                tab_groups: tab_groups.to_vec(),
                archived_tabs: archived_tabs.to_vec(),
                ad_block_exceptions: ad_block_exceptions.clone(),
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
                        self.split_drag_origin.or(self.split_view),
                        &self.tabs,
                        &self.recently_closed,
                        &self.tab_groups,
                        &self.archived_tabs,
                        &self.ad_block_exceptions,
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
                                space.split_view,
                                &space.tabs,
                                &space.recently_closed,
                                &space.tab_groups,
                                &space.archived_tabs,
                                &space.ad_block_exceptions,
                            )
                        })
                }
            })
            .collect();
        SavedSession {
            main_frame: self.main_frame,
            tab_window: self.renderer.tab_window().or(self.pending_window),
            version: 1,
            profile_id: self.profile_id.clone(),
            sidebar_open: self.sidebar_open,
            sidebar_width: self.sidebar_width.round() as u16,
            new_tabs_first: self.new_tabs_first,
            tab_suspension: self.tab_suspension,
            top_tabs: self.top_tabs,
            automatic_picture_in_picture: self.automatic_picture_in_picture,
            translucent_chrome: self.translucent_chrome,
            search_engine: self.search_engine,
            color_scheme: self.color_scheme,
            page_darkening: self.page_darkening.clone(),
            translucent_menus: self.translucent_menus,
            roomy_tabs: self.roomy_tabs,
            large_tab_labels: Some(self.large_tab_labels),
            toolbar_layout: self.toolbar_layout,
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

    pub(crate) fn download_rows(&self, space: &str) -> Vec<crate::downloads::DownloadRow> {
        self.renderer.download_rows(space)
    }

    pub(crate) fn cancel_download(&self, space: &str, id: crate::downloads::DownloadId) {
        self.renderer.cancel_download(space, id);
    }

    pub(crate) fn search_engine(&self) -> crate::address_input::SearchEngine {
        self.search_engine
    }

    pub(crate) fn set_search_engine(&mut self, engine: crate::address_input::SearchEngine) -> bool {
        if let Some(store) = &self.session_store {
            let mut session = self.saved_session();
            session.search_engine = engine;
            if store.write_now(|store| store.checkpoint(session)).is_err() {
                return false;
            }
        }
        self.search_engine = engine;
        self.renderer.set_search_engine(engine);
        true
    }

    pub(crate) fn color_scheme(&self) -> ColorScheme {
        self.color_scheme
    }

    pub(crate) fn page_darkening(&self) -> &crate::page_darkening::PageDarkening {
        &self.page_darkening
    }

    pub(crate) fn toggle_page_darkening(&mut self) {
        let mut settings = self.page_darkening.clone();
        settings.enabled = !settings.enabled;
        self.set_page_darkening(settings);
    }

    pub(crate) fn set_page_darkening_exception(&mut self, hostname: String, excepted: bool) {
        if self.is_private() && excepted {
            return;
        }
        let mut settings = self.page_darkening.clone();
        let changed = if excepted {
            settings.exceptions.insert(hostname)
        } else {
            settings.exceptions.remove(&hostname)
        };
        if changed {
            self.set_page_darkening(settings);
        }
    }

    fn set_page_darkening(&mut self, settings: crate::page_darkening::PageDarkening) {
        let previous = std::mem::replace(&mut self.page_darkening, settings);
        if self.save_chrome_appearance(Self::saved_session) {
            self.renderer.set_page_darkening(&self.page_darkening);
        } else {
            self.page_darkening = previous;
        }
    }

    pub(crate) fn chrome(&self) -> ChromePalette {
        self.chrome_tone.palette()
    }

    fn toolbar_palette(&self) -> ChromePalette {
        if self.address_editor_url.is_empty() {
            return ChromePalette::for_page(self.appearance.background());
        }
        self.renderer
            .toolbar_color(self.active_tab)
            .map(ChromePalette::for_page)
            .unwrap_or_else(|| self.chrome())
    }

    fn chrome_background(&self) -> u32 {
        match self.chrome_tone {
            ChromeTone::Light => self.appearance.light_background(),
            ChromeTone::Dark => self.appearance.background(),
        }
    }

    fn chrome_accent(&self) -> u32 {
        match self.chrome_tone {
            ChromeTone::Light => self.appearance.accent_text_on(self.chrome_background()),
            ChromeTone::Dark => self.appearance.accent_text(),
        }
    }

    pub(crate) fn update_chrome_tone(&mut self, window: &Window) -> bool {
        let tone = self.color_scheme.tone(window.appearance());
        if self.chrome_tone == tone {
            return false;
        }
        self.chrome_tone = tone;
        self.sync_renderer_layout(window);
        true
    }

    pub(crate) fn set_color_scheme(&mut self, scheme: ColorScheme, window: &Window) {
        let previous = std::mem::replace(&mut self.color_scheme, scheme);
        if self.save_chrome_appearance(Self::saved_session) {
            self.update_chrome_tone(window);
        } else {
            self.color_scheme = previous;
        }
    }

    pub(crate) fn translucent_chrome(&self) -> bool {
        self.translucent_chrome
    }

    pub(crate) fn toggle_translucent_chrome(&mut self) {
        self.translucent_chrome = !self.translucent_chrome;
        if !self.save_chrome_appearance(Self::saved_session) {
            self.translucent_chrome = !self.translucent_chrome;
        }
    }

    pub(crate) fn translucent_menus(&self) -> bool {
        self.translucent_menus
    }

    pub(crate) fn toggle_translucent_menus(&mut self) {
        self.translucent_menus = !self.translucent_menus;
        if !self.save_chrome_appearance(Self::saved_session) {
            self.translucent_menus = !self.translucent_menus;
        }
    }

    pub(crate) fn roomy_tabs(&self) -> bool {
        self.roomy_tabs
    }

    pub(crate) fn toggle_roomy_tabs(&mut self) {
        self.roomy_tabs = !self.roomy_tabs;
        if !self.save_chrome_appearance(Self::saved_session) {
            self.roomy_tabs = !self.roomy_tabs;
        }
    }

    pub(crate) fn large_tab_labels(&self) -> bool {
        self.large_tab_labels
    }

    pub(crate) fn toggle_large_tab_labels(&mut self) {
        self.large_tab_labels = !self.large_tab_labels;
        if !self.save_chrome_appearance(Self::saved_session) {
            self.large_tab_labels = !self.large_tab_labels;
        }
    }

    pub(crate) fn toolbar_layout(&self) -> ToolbarLayout {
        self.toolbar_layout
    }

    pub(crate) fn set_toolbar_layout(&mut self, layout: ToolbarLayout, window: &Window) {
        let previous = std::mem::replace(&mut self.toolbar_layout, layout);
        if self.save_chrome_appearance(Self::saved_session) {
            self.set_address_hovered(false);
            self.sync_renderer_layout(window);
        } else {
            self.toolbar_layout = previous;
        }
    }

    pub(crate) fn browser_layout_is_default(&self) -> bool {
        self.sidebar_open
            && self.sidebar_width.round() as u16 == crate::session_store::default_sidebar_width()
            && !self.top_tabs
            && self.translucent_chrome == crate::session_store::DEFAULT_TRANSLUCENT_CHROME
            && !self.translucent_menus
            && !self.roomy_tabs
            && !self.large_tab_labels
            && self.toolbar_layout == ToolbarLayout::preferred()
    }

    pub(crate) fn reset_browser_layout(&mut self, window: &Window) {
        if self.browser_layout_is_default() {
            return;
        }
        let sidebar_width = crate::session_store::default_sidebar_width();
        let toolbar_layout = ToolbarLayout::preferred();
        if !self.save_chrome_appearance(|shell| SavedSession {
            sidebar_open: true,
            sidebar_width,
            top_tabs: false,
            translucent_chrome: crate::session_store::DEFAULT_TRANSLUCENT_CHROME,
            translucent_menus: false,
            roomy_tabs: false,
            large_tab_labels: Some(false),
            toolbar_layout,
            ..shell.saved_session()
        }) {
            return;
        }

        self.set_sidebar_open(true);
        self.sidebar_width = f32::from(sidebar_width);
        self.resizing_sidebar = false;
        self.divider_hovered = false;
        self.top_tabs = false;
        self.tab_group_menu = None;
        self.tab_strip = Default::default();
        self.translucent_chrome = crate::session_store::DEFAULT_TRANSLUCENT_CHROME;
        self.translucent_menus = false;
        self.roomy_tabs = false;
        self.large_tab_labels = false;
        self.toolbar_layout = toolbar_layout;
        self.set_address_hovered(false);
        self.sync_renderer_layout(window);
    }

    fn save_chrome_appearance(&mut self, snapshot: impl FnOnce(&Self) -> SavedSession) -> bool {
        if let Some(store) = &self.session_store
            && let Err(error) = store.write_now(|store| store.checkpoint(snapshot(self)))
        {
            self.session_save_error = Some("chrome-appearance-save-failed");
            crate::diagnostics::event(&format!("chrome.appearance.save_failed={error}"));
            return false;
        }
        if self.chrome_appearance_save_failed() {
            self.session_save_error = None;
        }
        true
    }

    pub(crate) fn chrome_appearance_save_failed(&self) -> bool {
        self.session_save_error == Some("chrome-appearance-save-failed")
    }

    pub(crate) fn chrome_backdrop_needs_refresh(&self) -> bool {
        self.chrome_backdrop
            .needs_refresh(self.translucent_chrome, self.translucent_menus)
    }

    fn menu_background(&self, color: u32) -> Hsla {
        chrome::tint(color, self.chrome_backdrop.menu_opacity())
    }

    pub(crate) fn poll_media(&mut self) -> bool {
        self.renderer.poll_media(&self.space_id) && !self.focus_mode
    }

    pub(crate) fn poll_native_surfaces(&mut self, window: &Window) -> bool {
        self.renderer.sync_fullscreen();
        let docked = self.renderer.poll_tab_window();
        self.renderer.sample_terminal_view();
        let permissions_changed = self.renderer.poll_permissions(
            window,
            &self.space_id,
            &self.space_name,
            &self.localization,
        );
        self.renderer.poll_downloads(window) || permissions_changed || docked
    }

    pub(crate) fn sample_session_state(&mut self) -> bool {
        self.renderer.checkpoint_cookies();
        self.renderer.sample_page_scroll();
        self.poll_tab_suspension(Instant::now())
    }

    pub(crate) fn sample_page_scroll(&self) {
        self.renderer.sample_page_scroll();
    }

    pub(crate) fn page_scroll_pending(&self) -> bool {
        self.renderer.page_scroll_pending()
    }

    pub(crate) fn set_session_checkpoint_failed(&mut self, failed: bool) -> bool {
        std::mem::replace(&mut self.session_checkpoint_failed, failed) != failed
    }
}

pub(super) fn maximum_sidebar_width(available_width: f32) -> f32 {
    (available_width - 320.).clamp(f32::from(MIN_SIDEBAR_WIDTH), f32::from(MAX_SIDEBAR_WIDTH))
}

impl Render for BrowserShell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.media_panel
            .refresh(self.renderer.media_cards(&self.space_id));
        if let Some(updater) = cx.try_global::<crate::platform::Updater>() {
            updater.set_visible(
                self.update_available
                    && self.sidebar_open
                    && self.sidebar_progress == 1.
                    && !self.focus_mode
                    && !self.space_picker_open
                    && self.tab_group_menu.is_none()
                    && self.tab_switcher.is_none()
                    && self.peek.is_none(),
            );
        }
        let viewport_width = f32::from(window.viewport_size().width);
        let sidebar_width = self.visible_sidebar_width(viewport_width);
        let layout = self.chrome_layout(viewport_width, sidebar_width);
        let translucent = self.chrome_backdrop.update(
            window,
            self.translucent_chrome,
            self.translucent_menus,
            self.chrome_tone,
        );
        let opacity = if translucent { 0.72 } else { 1. };
        div()
            .id("browser-shell")
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(chrome::tint(self.chrome_background(), opacity))
            .text_size(px(15.))
            .text_color(rgb(self.chrome().text))
            .when(self.peek.is_some(), |shell| {
                shell.on_key_down(cx.listener(|shell, event: &KeyDownEvent, _, cx| {
                    if event.keystroke.key == "escape" && shell.dismiss_peek() {
                        cx.stop_propagation();
                        cx.notify();
                    }
                }))
            })
            .when(self.focus_mode, |window| {
                window.child(toolbar::render_focus(self, cx))
            })
            .when(!self.focus_mode, |window| {
                window.child(toolbar::render(self, layout, sidebar_width, cx))
            })
            .when(self.show_top_tabs(), |window| {
                window.child(tab_strip::render(self, cx))
            })
            .when(self.show_bookmark_bar(), |window| {
                window.children(self.bookmark_bar.render(self, cx))
            })
            .child(sidebar::render(self, sidebar_width, viewport_width, cx))
    }
}

#[cfg(test)]
mod tests {
    use super::{BrowserTab, SavedSession, bounded_title};
    use watra_engine_api::MAX_PAGE_TITLE_CHARS;

    #[test]
    fn address_refresh_preserves_the_title_of_the_same_page() {
        let url = "https://example.test/visited";
        let session = SavedSession::fresh();
        let mut saved_tab = session.active_space().tabs[0].clone();
        saved_tab.title = "Previous page".into();
        saved_tab.url = Some("https://example.test/previous".into());
        let mut tab = BrowserTab::from(&saved_tab);

        tab.set_title("Visit ready".into(), Some(url));
        tab.set_location_title(url, "example.test".into());
        tab.set_location_title(
            "https://example.test/visited#details",
            "example.test".into(),
        );
        assert_eq!(tab.title, "Visit ready");

        tab.set_location_title("https://example.test/other", "example.test".into());
        assert_eq!(tab.title, "example.test");
    }

    #[test]
    fn page_title_limit_keeps_unicode_characters_intact() {
        let title = "🔥".repeat(MAX_PAGE_TITLE_CHARS + 1);
        let bounded = bounded_title(&title);
        assert_eq!(bounded.chars().count(), MAX_PAGE_TITLE_CHARS);
        assert_eq!(bounded, "🔥".repeat(MAX_PAGE_TITLE_CHARS));
    }
}
