use super::{BrowserShell, chrome, sidebar};
use crate::{address_layout::TAB_STRIP_HEIGHT, diagnostics};
use gpui::{prelude::*, *};
use std::cell::Cell;

#[derive(Default)]
pub(super) struct TabStrip {
    scroll: ScrollHandle,
    revealed_tab: Cell<Option<(u64, usize)>>,
}

impl BrowserShell {
    pub(crate) fn top_tabs(&self) -> bool {
        self.top_tabs
    }

    pub(crate) fn toggle_top_tabs(&mut self) {
        self.session_save_error = None;
        self.top_tabs = !self.top_tabs;
        if let Some(store) = &self.session_store
            && let Err(error) = store.write_now(|store| store.checkpoint(self.saved_session()))
        {
            self.top_tabs = !self.top_tabs;
            self.session_save_error = Some("tab-layout-save-failed");
            diagnostics::event(&format!("tab.layout.save_failed={error}"));
        }
        self.tab_strip.revealed_tab.set(None);
    }

    pub(crate) fn tab_layout_save_failed(&self) -> bool {
        self.session_save_error == Some("tab-layout-save-failed")
    }
}

pub(super) fn render(shell: &BrowserShell, cx: &mut Context<BrowserShell>) -> impl IntoElement {
    let pinned = shell.tabs.iter().filter(|tab| tab.pinned_url.is_some());
    let regular = shell.tabs.iter().filter(|tab| tab.pinned_url.is_none());
    let tabs = pinned.chain(regular);
    if let Some(index) = tabs.clone().position(|tab| tab.id == shell.active_tab) {
        let current = Some((shell.active_tab, index));
        if shell.tab_strip.revealed_tab.replace(current) != current {
            shell.tab_strip.scroll.scroll_to_item(index);
        }
    }

    div()
        .h(px(TAB_STRIP_HEIGHT))
        .px(px(8.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap_1()
        .border_b_1()
        .border_color(rgba(chrome::LINE))
        .child(
            div()
                .id("top-tabs")
                .min_w(px(0.))
                .flex_1()
                .flex()
                .gap_1()
                .overflow_x_scroll()
                .track_scroll(&shell.tab_strip.scroll)
                .children(tabs.map(|tab| sidebar::tab_row(shell, tab, Some(px(156.)), cx))),
        )
        .child(sidebar::new_tab(shell, true, cx))
}
