use crate::downloads::{DownloadId, DownloadRow};
use crate::{
    address_layout::ToolbarLayout,
    address_suggestions::AddressCandidate,
    content_blocking::SiteExceptions,
    media_playback::{MediaAction, MediaCard},
    session_store::ScrollPosition,
    split_view::SplitView,
};
use gpui::{App, Window};
use raw_window_handle::RawWindowHandle;
use std::num::NonZeroU32;
use watra_engine_api::BrowserEngine;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum PermissionKind {
    Location,
    Notifications,
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct SitePermission {
    pub(crate) origin: String,
    pub(crate) kind: PermissionKind,
    pub(crate) allowed: bool,
}

#[derive(Clone, Copy)]
pub(crate) enum PageZoom {
    In,
    Out,
    Reset,
}

pub(crate) enum PeekEvent {
    Cancel,
    RendererAvailability(bool),
    AddressChanged,
}

#[derive(Clone, Copy)]
pub(crate) struct RendererLayout {
    pub(crate) viewport_width: f32,
    pub(crate) viewport_height: f32,
    pub(crate) sidebar_width: f32,
    pub(crate) page_top: f32,
    pub(crate) split_view: Option<SplitView>,
    pub(crate) show_space_switcher: bool,
    pub(crate) chrome_tone: crate::chrome_theme::ChromeTone,
    pub(crate) toolbar_layout: ToolbarLayout,
}

pub(crate) struct InitialPage<'a> {
    pub(crate) url: &'a str,
    pub(crate) scroll_position: Option<ScrollPosition>,
    pub(crate) pdf_page: Option<NonZeroU32>,
}

pub(crate) enum TabSuspension {
    Checking,
    Protected,
    Idle(ScrollPosition),
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum TerminalPresentation {
    #[default]
    Page,
    Ascii,
    Text,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct PdfPage {
    pub(crate) page: u32,
    pub(crate) total: u32,
}

pub(crate) struct PdfCard {
    pub(crate) document: String,
    pub(crate) progress: PdfPage,
}

#[derive(Clone, Copy)]
pub(crate) enum PdfStep {
    Previous,
    Next,
}

/// Native surface lifecycle boundary between shared UI and rendering backends.
pub(crate) trait RendererHost {
    fn site_task(
        &self,
        space: &str,
        request: crate::site_data::Request,
    ) -> Option<crate::site_data::Task>;
    fn prepare_space_clear(&self, space: &str) -> Option<crate::site_data::ScheduledClear>;
    fn initialize(
        &mut self,
        parent: RawWindowHandle,
        layout: RendererLayout,
        space_id: &str,
        tab_id: u64,
        page: InitialPage<'_>,
        address: &str,
    ) -> Option<Box<dyn BrowserEngine>>;
    /// Prepares a browser without changing the visible tab.
    fn create_tab(
        &mut self,
        parent: RawWindowHandle,
        layout: RendererLayout,
        space_id: &str,
        tab_id: u64,
        page: InitialPage<'_>,
    ) -> Option<Box<dyn BrowserEngine>>;
    fn open_peek(
        &mut self,
        parent: RawWindowHandle,
        layout: RendererLayout,
        space_id: &str,
        url: &str,
    ) -> Option<Box<dyn BrowserEngine>>;
    fn close_peek(&mut self, show_source: bool);
    fn drain_peek_events(&self) -> Vec<PeekEvent>;
    fn set_peek_visible(&self, visible: bool);
    fn activate_tab(&mut self, tab_id: u64, show_page: bool, second_pane: Option<(u64, bool)>);
    fn focused_second_pane(&self) -> Option<u64>;
    fn hide_tab_for_switcher(&mut self) -> bool;
    fn restore_tab_focus(&self);
    fn picture_in_picture(&mut self, tab_id: u64, close_only: bool);
    fn set_automatic_picture_in_picture(&mut self, active: bool);
    fn picture_in_picture_source(&self) -> Option<u64>;
    fn set_page_darkening(&mut self, settings: &crate::page_darkening::PageDarkening);
    fn terminal_view(&self, tab_id: u64) -> Option<TerminalPresentation>;
    fn set_terminal_view(&self, tab_id: u64, mode: TerminalPresentation);
    fn set_tab_audio_muted(&self, tab_id: u64, muted: bool) -> bool;
    fn close_tab(
        &mut self,
        tab_id: u64,
        space_id: &str,
        stable_id: &str,
        focus_replacement: Option<u64>,
    );
    fn check_tab_activity(&mut self, tab_id: u64, space_id: &str, url: &str) -> TabSuspension;
    fn cancel_tab_activity_check(&mut self);
    fn suspend_tab(&mut self, tab_id: u64, url: &str);
    fn download_rows(&self, space: &str) -> Vec<DownloadRow>;
    fn cancel_download(&self, space: &str, id: DownloadId);
    fn site_permissions(&self, space: &str) -> Option<Vec<SitePermission>>;
    fn reset_permission(&self, space: &str, row: &SitePermission) -> bool;
    fn move_to_window(
        &mut self,
        id: u64,
        frame: Option<crate::session_store::WindowFrame>,
        title: &str,
    );
    fn tab_window(&self) -> Option<crate::session_store::SavedTabWindow>;
    fn set_window_origin(&self, id: u64, url: &str);
    fn dock_tab(&mut self);
    fn poll_tab_window(&mut self) -> bool;
    fn hide_main_window(&mut self, window: &Window) -> bool;
    fn sync_fullscreen(&self);
    fn poll_permissions(
        &self,
        window: &Window,
        space: &str,
        name: &str,
        localization: &crate::localization::Localization,
    ) -> bool;
    fn poll_downloads(&mut self, window: &Window) -> bool;
    fn blocked_requests(&self, space: &str, site: &str)
    -> crate::content_blocking::BlockingSummary;
    fn reset_blocked_requests(
        &self,
        space: &str,
        site: &str,
        scope: crate::content_blocking::ResetScope,
    );
    fn set_ad_block_exceptions(&mut self, space_id: &str, exceptions: &SiteExceptions);
    fn pdf_position(&self, tab_id: u64, url: &str, saved: Option<NonZeroU32>)
    -> Option<NonZeroU32>;
    fn toolbar_color(&self, tab_id: u64) -> Option<u32>;
    fn article_progress(&self, space: &str) -> Vec<(u64, u8)>;
    fn pdf_cards(&self, space: &str) -> Vec<(u64, PdfCard)>;
    fn step_pdf(&self, space: &str, tab_id: u64, document: &str, step: PdfStep);
    fn media_cards(&self, space: &str) -> Vec<(u64, MediaCard)>;
    fn control_media(&self, tab_id: u64, document: &str, player: u32, action: MediaAction);
    fn poll_media(&mut self, space: &str) -> bool;
    fn release_space(&mut self, space_id: &str);
    fn update_new_tab_background(&self, space_id: &str, background: u32);
    fn space_storage_unavailable(&self, space_id: &str) -> bool;
    fn checkpoint_cookies(&self);
    fn sample_terminal_view(&self);
    fn sample_page_scroll(&self);
    fn page_scroll_pending(&self) -> bool;
    fn scroll_position(
        &self,
        tab_id: u64,
        url: &str,
        saved: Option<ScrollPosition>,
    ) -> Option<ScrollPosition>;
    fn sync_layout(&mut self, parent: RawWindowHandle, layout: RendererLayout);
    fn refresh_address_candidates(&self, candidates: Vec<AddressCandidate>);
    fn zoom_page(&self, command: PageZoom);
    fn set_search_engine(&mut self, engine: crate::address_input::SearchEngine);
    fn focus_address(&self, candidates: Vec<AddressCandidate>, tabs_only: bool);
    fn focus_find(&mut self, parent: RawWindowHandle, page_top: f32);
    fn step_find(&self, forward: bool);
    fn close_find(&self);
    fn address_extra_rows(&self) -> usize;
    fn set_address(&self, url: &str);
    fn begin_window_drag(&self, window: &Window, cx: &mut App);
    fn detach_session(&mut self);
}
