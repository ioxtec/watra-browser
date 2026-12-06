use crate::{
    address_suggestions::AddressCandidate, session_store::ScrollPosition,
    space_appearance::SpaceTheme,
};
use gpui::{App, Window};
use raw_window_handle::RawWindowHandle;
use watra_engine_api::BrowserEngine;

#[derive(Clone, Copy)]
pub(crate) struct RendererLayout {
    pub(crate) viewport_width: f32,
    pub(crate) viewport_height: f32,
    pub(crate) sidebar_width: f32,
}

pub(crate) struct InitialPage<'a> {
    pub(crate) url: &'a str,
    pub(crate) scroll_position: Option<ScrollPosition>,
}

pub(crate) enum TabSuspension {
    Checking,
    Protected,
    Idle(ScrollPosition),
}

/// Native surface lifecycle boundary between shared UI and rendering backends.
pub(crate) trait RendererHost {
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
    fn activate_tab(&mut self, tab_id: u64, show_page: bool);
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
    fn release_space(&mut self, space_id: &str);
    fn update_new_tab_theme(&self, space_id: &str, theme: SpaceTheme);
    fn space_storage_unavailable(&self, space_id: &str) -> bool;
    fn checkpoint_cookies(&self);
    fn sample_active_scroll(&self);
    fn active_scroll_pending(&self) -> bool;
    fn scroll_position(
        &self,
        tab_id: u64,
        url: &str,
        saved: Option<ScrollPosition>,
    ) -> Option<ScrollPosition>;
    fn sync_layout(&mut self, parent: RawWindowHandle, layout: RendererLayout);
    fn focus_address(&self, candidates: Vec<AddressCandidate>, tabs_only: bool);
    fn focus_find(&mut self, parent: RawWindowHandle);
    fn step_find(&self, forward: bool);
    fn close_find(&self);
    fn address_extra_rows(&self) -> usize;
    fn set_address(&self, url: &str);
    fn begin_window_drag(&self, window: &Window, cx: &mut App);
    fn detach_session(&mut self);
}
