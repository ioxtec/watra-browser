use super::{Bookmark, BookmarkStore, open};
use crate::{
    address_layout::{BOOKMARK_BAR_HEIGHT, PAGE_INSET},
    browser_shell::{BrowserShell, SpaceNavigationTarget},
    diagnostics,
};
use gpui::{prelude::*, *};
use std::rc::Rc;

pub(crate) struct BookmarkBar {
    store: Option<Rc<BookmarkStore>>,
    entries: Option<Vec<Bookmark>>,
    scroll: ScrollHandle,
}

impl BookmarkBar {
    pub(crate) fn new(store: Option<Rc<BookmarkStore>>, space: &str) -> Self {
        let mut bar = Self {
            store,
            entries: None,
            scroll: ScrollHandle::new(),
        };
        bar.reload(space);
        bar
    }

    pub(crate) fn visible(&self) -> bool {
        self.entries.is_some()
    }

    pub(crate) fn change_space(&mut self, space: &str) {
        self.scroll.set_offset(point(px(0.), px(0.)));
        self.reload(space);
    }

    pub(crate) fn reload(&mut self, space: &str) {
        self.entries = None;
        let Some(store) = self.store.as_deref() else {
            return;
        };
        match load_entries(store, space) {
            Ok(bookmarks) => self.entries = bookmarks,
            Err(error) => diagnostics::event(&format!("bookmarks.bar.load_failed={error}")),
        }
    }

    pub(crate) fn toggle(&mut self, space: &str) -> Result<(), &'static str> {
        let Some(store) = self.store.as_deref() else {
            return Err("bookmarks-unavailable");
        };
        let result = store.bar_enabled(space).and_then(|visible| {
            let entries = if visible {
                None
            } else {
                Some(store.list(space)?)
            };
            store.set_bar_enabled(space, !visible)?;
            Ok(entries.map(unfiled))
        });
        match result {
            Ok(entries) => {
                self.entries = entries;
                self.scroll.set_offset(point(px(0.), px(0.)));
                Ok(())
            }
            Err(error) => {
                diagnostics::event(&format!("bookmarks.bar.save_failed={error}"));
                Err("bookmarks-write-failed")
            }
        }
    }

    pub(crate) fn render(
        &self,
        shell: &BrowserShell,
        cx: &mut Context<BrowserShell>,
    ) -> Option<Div> {
        let bookmarks = self.entries.as_ref()?;
        let palette = shell.chrome();
        let store = self.store.clone();
        let sidebar_space = shell.active_space_id().to_owned();
        let browse_label = shell.localization.text("bookmarks-title");
        let links = div()
            .id("bookmark-bar-links")
            .min_w_0()
            .flex()
            .flex_1()
            .items_center()
            .gap_1()
            .overflow_x_scroll()
            .track_scroll(&self.scroll)
            .children(bookmarks.iter().map(|bookmark| {
                let url = bookmark.url.clone();
                let space = sidebar_space.clone();
                chip(
                    palette,
                    ElementId::Name(bookmark.id.clone().into()),
                    bookmark.title.clone(),
                )
                .max_w(px(168.))
                .on_click(cx.listener(move |shell, _, window, cx| {
                    if shell.active_space_id() == space
                        && shell.navigate_in_space(
                            &space,
                            &url,
                            SpaceNavigationTarget::NewTab,
                            window,
                        )
                    {
                        cx.notify();
                    }
                }))
            }));
        Some(
            div()
                .h(px(BOOKMARK_BAR_HEIGHT))
                .flex()
                .flex_shrink_0()
                .items_center()
                .px(px(PAGE_INSET + 3.))
                .gap_2()
                .child(
                    chip(palette, "open-bookmark-manager", browse_label)
                        .bg(rgba(palette.hover))
                        .on_click(move |_, window, cx| {
                            let Some(browser) = window.window_handle().downcast::<BrowserShell>()
                            else {
                                return;
                            };
                            let store = store.clone();
                            cx.defer(move |cx| open(browser, store, false, cx));
                        }),
                )
                .child(links),
        )
    }
}

fn load_entries(store: &BookmarkStore, space: &str) -> rusqlite::Result<Option<Vec<Bookmark>>> {
    if !store.bar_enabled(space)? {
        return Ok(None);
    }
    store.list(space).map(unfiled).map(Some)
}

fn unfiled(bookmarks: Vec<Bookmark>) -> Vec<Bookmark> {
    bookmarks
        .into_iter()
        .filter(|bookmark| bookmark.folder_id.is_none())
        .collect()
}

fn chip(
    palette: crate::chrome_theme::ChromePalette,
    id: impl Into<ElementId>,
    title: String,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex_shrink_0()
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis()
        .rounded_md()
        .px_2()
        .py_1()
        .text_sm()
        .cursor_pointer()
        .hover(|style| style.bg(rgba(palette.pressed)))
        .child(title)
}
