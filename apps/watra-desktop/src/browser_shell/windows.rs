use super::BrowserShell;
use gpui::Window;

impl BrowserShell {
    pub(crate) fn hide_main_if_detached(&mut self, window: &Window) -> bool {
        self.renderer.hide_main_window(window)
    }

    pub(crate) fn update_window_origin(&self, id: u64, address: &str) {
        self.renderer.set_window_origin(id, address);
    }

    fn detach_tab(&mut self, id: u64, frame: Option<crate::session_store::WindowFrame>) {
        self.renderer
            .move_to_window(id, frame, &self.tab_window_title());
        if let Some(url) = self.tab_page_url(id) {
            self.update_window_origin(id, &url);
        }
    }

    fn tab_window_title(&self) -> String {
        if self.is_private() {
            format!(
                "Watra — {} — {}",
                self.localization.text("private-badge"),
                self.space_name
            )
        } else {
            format!("Watra — {}", self.space_name)
        }
    }

    pub(crate) fn move_tab_to_window(&mut self, window: &Window) {
        if self.active_renderer_stopped() || self.navigation_core.borrow().is_none() {
            return;
        }
        self.dismiss_address_editor();
        self.dismiss_peek();
        self.dismiss_tab_switcher();
        self.renderer.close_find();
        let id = self.active_tab;
        let frame = self.renderer.tab_window().map(|w| w.frame);
        let replacement = self
            .split_view
            .and_then(|split| split.other(id))
            .or_else(|| self.tabs.iter().find(|t| t.id != id).map(|t| t.id));
        if let Some(next) = replacement {
            self.activate_tab(next, window);
        } else {
            self.create_tab_at(window, None);
            self.dismiss_address_editor();
        }
        if self.active_tab == id {
            return;
        }
        self.split_view = None;
        self.split_drag_origin = None;
        self.show_active_tab();
        self.sync_renderer_layout(window);
        self.detach_tab(id, frame);
        self.checkpoint_session("window.move");
    }

    pub(super) fn restore_tab_window(&mut self, window: &Window) {
        let Some(saved) = self.pending_window else {
            return;
        };
        if self.navigation_core.borrow().is_none() {
            return;
        }
        self.pending_window = None;
        if self.active_tab == saved.tab_id
            || self
                .split_view
                .is_some_and(|s| s.other(saved.tab_id).is_some())
        {
            return;
        }
        self.prepare_background_tab(saved.tab_id, window);
        if self
            .tabs
            .iter()
            .any(|t| t.id == saved.tab_id && t.session.is_some())
        {
            self.detach_tab(saved.tab_id, Some(saved.frame));
        }
    }
}
