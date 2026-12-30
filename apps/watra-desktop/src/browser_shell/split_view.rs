use super::{BrowserShell, new_tab};
use crate::{
    address_layout::page_bounds, diagnostics, renderer_host::InitialPage, split_view::SplitView,
};
use gpui::Window;
use raw_window_handle::HasWindowHandle;
use watra_core::BrowserCore;

impl BrowserShell {
    pub(crate) fn toggle_split_view(&mut self, window: &Window) {
        if self.split_view.is_some() {
            self.apply_split_view(None, window);
            return;
        }
        let Some(index) = self.tabs.iter().position(|tab| tab.id == self.active_tab) else {
            return;
        };
        let next = self.tabs.get(index + 1).or_else(|| self.tabs.first());
        if let Some(tab) = next {
            self.split_with(tab.id, window);
        }
    }

    pub(super) fn split_with(&mut self, tab_id: u64, window: &Window) {
        if tab_id != self.active_tab && self.tabs.iter().any(|tab| tab.id == tab_id) {
            self.apply_split_view(Some(SplitView::new(self.active_tab, tab_id)), window);
        }
    }

    fn apply_split_view(&mut self, split: Option<SplitView>, window: &Window) {
        if !self.save_split_view(split) {
            return;
        }
        self.dismiss_peek();
        self.dismiss_tab_switcher();
        self.split_view = split;
        self.split_drag_origin = None;
        self.prepare_split_partner(window);
        self.show_active_tab();
        self.sync_renderer_layout(window);
    }

    fn save_split_view(&mut self, split: Option<SplitView>) -> bool {
        if let Some(store) = &self.session_store {
            let mut session = self.saved_session();
            session.active_space_mut().split_view = split;
            if let Err(error) = store.write_now(|store| store.save(session)) {
                self.session_save_error = Some("split-view-save-failed");
                diagnostics::event(&format!("split.view.save_failed={error}"));
                return false;
            }
        }
        self.session_save_error = None;
        true
    }

    pub(super) fn prepare_split_partner(&mut self, window: &Window) {
        let Some(id) = self
            .split_view
            .and_then(|split| split.other(self.active_tab))
        else {
            return;
        };
        self.prepare_background_tab(id, window);
    }

    pub(super) fn prepare_background_tab(&mut self, id: u64, window: &Window) {
        let Some(index) = self
            .tabs
            .iter()
            .position(|tab| tab.id == id && tab.session.is_none())
        else {
            return;
        };
        let Ok(handle) = HasWindowHandle::window_handle(window) else {
            return;
        };
        let destination = self.tabs[index].restored_url.clone().unwrap_or_else(|| {
            new_tab::url(
                &self.localization,
                self.appearance.background(),
                self.is_private(),
            )
        });
        if let Some(engine) = self.renderer.create_tab(
            handle.as_raw(),
            self.renderer_layout(window),
            &self.space_id,
            id,
            InitialPage {
                url: &destination,
                scroll_position: self.tabs[index].restored_scroll,
                pdf_page: self.tabs[index].restored_pdf_page,
            },
        ) {
            self.tabs[index].session = Some(BrowserCore::new(engine));
            self.show_active_tab();
        }
    }

    pub(crate) fn activate_focused_split_pane(&mut self, window: &Window) -> bool {
        if self.split_view.is_some()
            && let Some(id) = self.renderer.focused_second_pane()
        {
            self.activate_tab(id, window);
            return self.active_tab == id;
        }
        false
    }

    pub(super) fn begin_split_resize(&mut self) {
        self.split_drag_origin = self.split_view;
    }

    pub(super) fn track_split_resize(
        &mut self,
        x: f32,
        viewport_width: f32,
        pressed: bool,
    ) -> bool {
        let Some(origin) = self.split_drag_origin else {
            return false;
        };
        let page = page_bounds(viewport_width, self.visible_sidebar_width(viewport_width));
        let Some(split) = &mut self.split_view else {
            self.split_drag_origin = None;
            return false;
        };
        if pressed {
            return split.resize(page, x);
        }
        let split = *split;
        self.split_drag_origin = None;
        if split != origin && !self.save_split_view(Some(split)) {
            self.split_view = Some(origin);
        }
        true
    }
}
