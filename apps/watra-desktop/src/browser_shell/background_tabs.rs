use super::{BrowserCore, BrowserShell, BrowserTab, MAX_TABS_PER_SPACE, is_web_url};
use crate::{diagnostics, renderer_host::InitialPage};
use gpui::Window;
use raw_window_handle::HasWindowHandle;

impl BrowserShell {
    pub(crate) fn open_background_link(&mut self, opener: u64, url: &str, window: &Window) {
        if !is_web_url(url) {
            return;
        }
        let Some((space_id, _)) = self.tab_identity(opener) else {
            return;
        };
        let space_id = space_id.to_owned();
        let inactive_index = self
            .inactive_spaces
            .iter()
            .position(|space| space.id == space_id);
        let count = inactive_index.map_or(self.tabs.len(), |index| {
            self.inactive_spaces[index].tabs.len()
        });
        if count >= MAX_TABS_PER_SPACE {
            diagnostics::event("tab.create.limit_reached");
            return;
        }

        let tab_id = self.next_tab_id;
        let Some(next_tab_id) = tab_id.checked_add(1) else {
            diagnostics::event("tab.create.id_exhausted");
            return;
        };
        let initial_tab = self.new_tab_record(tab_id, Some(url), None);
        let insertion_index = if self.new_tabs_first { 0 } else { count };

        self.session_save_error = None;
        if let Some(store) = &self.session_store {
            let mut session = self.saved_session();
            let Some(space) = session.spaces.iter_mut().find(|space| space.id == space_id) else {
                return;
            };
            space.tabs.insert(insertion_index, initial_tab.clone());
            session.next_tab_id = next_tab_id;
            if let Err(error) = store.write_now(|store| store.save(session)) {
                self.session_save_error = Some("tab-open-save-failed");
                diagnostics::event(&format!("tab.open_background.save_failed={error}"));
                return;
            }
        }

        let mut tab = BrowserTab::from(&initial_tab);
        if let Ok(handle) = HasWindowHandle::window_handle(window) {
            tab.session = self
                .renderer
                .create_tab(
                    handle.as_raw(),
                    self.renderer_layout(window),
                    &space_id,
                    tab_id,
                    InitialPage {
                        url,
                        scroll_position: None,
                        pdf_page: None,
                    },
                )
                .map(BrowserCore::new);
        }
        let tabs = match inactive_index {
            Some(index) => &mut self.inactive_spaces[index].tabs,
            None => &mut self.tabs,
        };
        tabs.insert(insertion_index, tab);
        self.next_tab_id = next_tab_id;
    }
}
