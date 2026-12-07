use super::{
    BrowserShell, chrome, sidebar,
    sidebar::groups::{self, TabListItem},
};
use crate::{address_layout::TAB_STRIP_HEIGHT, diagnostics};
use gpui::{prelude::*, *};
use std::cell::Cell;

#[derive(Default)]
pub(super) struct TabStrip {
    scroll: ScrollHandle,
    revealed_tab: Cell<Option<(u64, usize, Pixels)>>,
}

impl BrowserShell {
    pub(crate) fn top_tabs(&self) -> bool {
        self.top_tabs
    }

    pub(crate) fn toggle_top_tabs(&mut self) {
        self.session_save_error = None;
        self.top_tabs = !self.top_tabs;
        self.tab_group_menu = None;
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
    let palette = shell.chrome();
    let pinned = shell
        .tabs
        .iter()
        .filter(|tab| tab.pinned_url.is_some())
        .map(|tab| TabListItem::Tab(tab, None));
    let items = groups::visible_items(&shell.tabs, &shell.tab_groups, shell.active_tab);
    let tabs: Vec<_> = pinned.chain(items).collect();
    let (tab_width, group_width) = if shell.roomy_tabs {
        (px(184.), px(156.))
    } else {
        (px(156.), px(136.))
    };
    if let Some(index) = tabs
        .iter()
        .position(|item| item.represents(shell.active_tab))
    {
        let current = Some((shell.active_tab, index, tab_width));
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
        .border_color(rgba(palette.line))
        .child(
            div()
                .id("top-tabs")
                .min_w(px(0.))
                .flex_1()
                .flex()
                .items_center()
                .gap_1()
                .overflow_x_scroll()
                .track_scroll(&shell.tab_strip.scroll)
                .children(tabs.into_iter().map(|item| {
                    match item {
                        TabListItem::Group(group, active) => {
                            groups::header(shell, group, active, Some(group_width), cx)
                                .into_any_element()
                        }
                        TabListItem::Tab(tab, Some(theme)) => div()
                            .flex_shrink_0()
                            .border_b_1()
                            .border_color(chrome::tint(theme.accent(), 0.6))
                            .child(sidebar::tab_row(shell, tab, Some(tab_width), cx))
                            .into_any_element(),
                        TabListItem::Tab(tab, None) => {
                            sidebar::tab_row(shell, tab, Some(tab_width), cx).into_any_element()
                        }
                    }
                })),
        )
        .child(sidebar::new_tab(shell, true, cx))
        .when_some(
            shell
                .session_save_error
                .filter(|error| error.starts_with("tab-group-")),
            |strip, error| {
                strip.child(
                    div()
                        .max_w(px(280.))
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .overflow_hidden()
                        .text_sm()
                        .text_color(rgb(palette.muted))
                        .child(shell.localization.text(error)),
                )
            },
        )
}
