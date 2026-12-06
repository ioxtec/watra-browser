use super::{AddResult, Bookmark, BookmarkStore, folders::Folder};
use crate::{
    browser_shell::{BrowserShell, SpaceNavigationTarget},
    diagnostics,
    localization::Localization,
    platform::macos::text_prompt,
    session_store::valid_space_name,
};
use gpui::{prelude::*, *};
use std::rc::Rc;
use watra_engine_api::MAX_PAGE_TITLE_CHARS;

mod folder_controls;

pub(crate) fn open(
    browser: WindowHandle<BrowserShell>,
    store: Option<Rc<BookmarkStore>>,
    add_current: bool,
    cx: &mut App,
) {
    let Ok((space_id, space_name, localization, status)) = browser.read_with(cx, |shell, _| {
        let space_id = shell.active_space_id();
        let status = add_current.then(|| save_current(shell, store.as_deref(), space_id));
        (
            space_id.to_owned(),
            shell.active_space_name().to_owned(),
            Localization::for_locale(shell.localization.locale().clone()),
            status,
        )
    }) else {
        return;
    };
    if status == Some("bookmarks-added") {
        let _ = browser.update(cx, |shell, window, cx| {
            shell.refresh_bookmark_bar(&space_id, window);
            cx.notify();
        });
    }
    let existing = cx
        .windows()
        .into_iter()
        .filter_map(|window| window.downcast::<BookmarksView>())
        .find(|window| {
            window
                .read_with(cx, |view, _| view.space_id == space_id)
                .unwrap_or(false)
        });
    if let Some(window) = existing {
        let _ = window.update(cx, |view, window, cx| {
            view.status = status;
            view.reload();
            window.activate_window();
            cx.notify();
        });
        return;
    }

    let Ok(browser_entity) = browser.entity(cx) else {
        return;
    };
    let title = heading(&localization, &space_name);
    let _ = cx.open_window(
        WindowOptions {
            titlebar: Some(TitlebarOptions {
                title: Some(title.into()),
                ..Default::default()
            }),
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(690.), px(530.)),
                cx,
            ))),
            ..Default::default()
        },
        move |window, cx| {
            cx.new(|cx: &mut Context<BookmarksView>| {
                let subscription =
                    cx.observe_in(&browser_entity, window, |view, browser, window, cx| {
                        let Some(name) = browser.read(cx).name_of_space(&view.space_id) else {
                            window.remove_window();
                            return;
                        };
                        if view.space_name != name {
                            view.space_name = name.to_owned();
                            window.set_window_title(&heading(&view.localization, name));
                            cx.notify();
                        }
                    });
                let mut view = BookmarksView {
                    space_id,
                    space_name,
                    browser,
                    localization,
                    store,
                    bookmarks: Vec::new(),
                    folders: Vec::new(),
                    active_folder: None,
                    moving_bookmark: None,
                    status,
                    filter: String::new(),
                    read_failed: false,
                    _browser_subscription: subscription,
                };
                view.reload();
                view
            })
        },
    );
}

fn heading(localization: &Localization, space_name: &str) -> String {
    format!("{} · {space_name}", localization.text("bookmarks-title"))
}

fn save_current(
    shell: &BrowserShell,
    store: Option<&BookmarkStore>,
    space_id: &str,
) -> &'static str {
    let Some(store) = store else {
        return "bookmarks-unavailable";
    };
    let Some(address) = shell.current_page_url() else {
        return "bookmarks-web-pages";
    };
    let title = shell
        .active_tab_history_identity()
        .map_or("", |(_, title)| title);
    match store.add(space_id, &address, title) {
        Ok(AddResult::Added) => "bookmarks-added",
        Ok(AddResult::AlreadySaved) => "bookmarks-already-saved",
        Ok(AddResult::InvalidAddress) => "bookmarks-web-pages",
        Err(error) => {
            diagnostics::event(&format!("bookmarks.add.failed={error}"));
            "bookmarks-write-failed"
        }
    }
}

struct BookmarksView {
    space_id: String,
    space_name: String,
    browser: WindowHandle<BrowserShell>,
    localization: Localization,
    store: Option<Rc<BookmarkStore>>,
    bookmarks: Vec<Bookmark>,
    folders: Vec<Folder>,
    active_folder: Option<String>,
    moving_bookmark: Option<String>,
    status: Option<&'static str>,
    filter: String,
    read_failed: bool,
    _browser_subscription: Subscription,
}

enum TextInput {
    Search,
    Rename { id: String, title: String },
    NewFolder,
    RenameFolder { id: String, name: String },
}

impl BookmarksView {
    fn export_html(&self, window: &Window, cx: &mut Context<Self>) {
        let home = std::env::var_os("HOME")
            .map(std::path::PathBuf::from)
            .unwrap_or_default();
        let receiver = cx.prompt_for_new_path(&home, Some("Watra Bookmarks.html"));
        let html = super::transfer::export_html(&self.bookmarks, &self.folders);
        cx.spawn_in(window, async move |view, cx| {
            let result = match receiver.await {
                Ok(Ok(Some(path))) => {
                    cx.background_spawn(async move { super::transfer::write_html(&path, &html) })
                        .await
                }
                Ok(Ok(None)) => return,
                Ok(Err(_)) | Err(_) => {
                    Err(std::io::Error::other("Could not select an export path"))
                }
            };
            let _ = view.update_in(cx, |view, _, cx| {
                view.status = Some(if result.is_ok() {
                    "bookmarks-exported"
                } else {
                    "bookmarks-export-failed"
                });
                cx.notify();
            });
        })
        .detach();
    }

    fn import_file(&self, window: &Window, cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(self.localization.text("bookmarks-import").into()),
        });
        cx.spawn_in(window, async move |view, cx| {
            let entries = match receiver.await {
                Ok(Ok(Some(paths))) => {
                    let Some(path) = paths.into_iter().next() else {
                        return;
                    };
                    cx.background_spawn(
                        async move { super::transfer::import::read_bookmarks(&path) },
                    )
                    .await
                }
                Ok(Ok(None)) => return,
                Ok(Err(_)) | Err(_) => {
                    Err(std::io::Error::other("Could not select an import file"))
                }
            };
            let _ = view.update_in(cx, |view, _, cx| {
                view.status = Some(match entries {
                    Ok(entries) => view.import_entries(entries, cx),
                    Err(_) => "bookmarks-import-failed",
                });
                cx.notify();
            });
        })
        .detach();
    }

    fn import_entries(
        &mut self,
        entries: Vec<super::transfer::import::ImportedBookmark>,
        cx: &mut Context<Self>,
    ) -> &'static str {
        if !self
            .browser
            .read_with(cx, |shell, _| shell.has_space(&self.space_id))
            .unwrap_or(false)
        {
            return "bookmarks-unavailable";
        }
        let Some(store) = self.store.as_deref() else {
            return "bookmarks-unavailable";
        };
        match store.import_bookmarks(&self.space_id, entries) {
            Ok(0) => "bookmarks-import-empty",
            Ok(_) => {
                self.reload();
                self.refresh_bar(cx);
                "bookmarks-imported"
            }
            Err(error) => {
                diagnostics::event(&format!("bookmarks.import.write_failed={error}"));
                "bookmarks-write-failed"
            }
        }
    }

    fn reload(&mut self) {
        let Some(store) = self.store.as_deref() else {
            self.read_failed = true;
            return;
        };
        match store.list(&self.space_id).and_then(|bookmarks| {
            store
                .folders(&self.space_id)
                .map(|folders| (bookmarks, folders))
        }) {
            Ok((bookmarks, folders)) => {
                if self
                    .active_folder
                    .as_ref()
                    .is_some_and(|id| !folders.iter().any(|folder| folder.id == *id))
                {
                    self.active_folder = None;
                }
                self.bookmarks = bookmarks;
                self.folders = folders;
                self.read_failed = false;
            }
            Err(error) => {
                diagnostics::event(&format!("bookmarks.list.failed={error}"));
                self.bookmarks.clear();
                self.folders.clear();
                self.read_failed = true;
            }
        }
    }

    fn remove(&mut self, id: &str) {
        let Some(store) = self.store.as_deref() else {
            return;
        };
        self.moving_bookmark = None;
        self.after_write(store.remove(&self.space_id, id), "remove");
    }

    fn after_write(&mut self, result: rusqlite::Result<()>, operation: &str) {
        self.status = match result {
            Ok(()) => None,
            Err(error) => {
                diagnostics::event(&format!("bookmarks.{operation}.failed={error}"));
                Some("bookmarks-write-failed")
            }
        };
        self.reload();
    }

    fn refresh_bar(&self, cx: &mut Context<Self>) {
        let browser = self.browser;
        let space = self.space_id.clone();
        cx.defer(move |app| {
            let _ = browser.update(app, |shell, window, cx| {
                shell.refresh_bookmark_bar(&space, window);
                cx.notify();
            });
        });
    }

    fn text_input(&self, input: TextInput, window: &Window, cx: &mut Context<Self>) {
        let input = Rc::new(input);
        let (title, old_text, confirm) = match input.as_ref() {
            TextInput::Search => (
                "bookmarks-search-title",
                self.filter.as_str(),
                "bookmarks-search",
            ),
            TextInput::NewFolder => ("bookmarks-folder-new-title", "", "space-rename-save"),
            TextInput::RenameFolder { name, .. } => (
                "bookmarks-folder-rename-title",
                name.as_str(),
                "space-rename-save",
            ),
            TextInput::Rename { title, .. } => (
                "bookmarks-rename-title",
                title.as_str(),
                "space-rename-save",
            ),
        };
        let async_window = window.to_async(cx);
        let executor = cx.foreground_executor().clone();
        let callback_input = input.clone();
        text_prompt::show(
            window,
            &self.localization.text(title),
            old_text,
            None,
            &self.localization.text(confirm),
            &self.localization.text("space-cancel"),
            move |text| {
                let mut window = async_window.clone();
                let input = callback_input.clone();
                executor
                    .spawn(async move {
                        let _ = window.update_root(|view, _, app| {
                            if let Ok(view) = view.downcast::<Self>() {
                                view.update(app, |view, cx| {
                                    view.accept_text(&input, text.trim());
                                    if !matches!(input.as_ref(), TextInput::Search) {
                                        view.refresh_bar(cx);
                                    }
                                    cx.notify();
                                });
                            }
                        });
                    })
                    .detach();
            },
        );
    }

    fn accept_text(&mut self, input: &TextInput, text: &str) {
        if matches!(input, TextInput::Search) {
            self.filter = text.to_owned();
            self.moving_bookmark = None;
            return;
        }

        let Some(store) = self.store.as_deref() else {
            return;
        };
        if text.is_empty() || text.chars().any(char::is_control) {
            self.status = Some("bookmarks-invalid-title");
            return;
        }
        let (result, operation) = match input {
            TextInput::Rename { id, .. } if text.chars().count() <= MAX_PAGE_TITLE_CHARS => {
                (store.rename(&self.space_id, id, text), "rename")
            }
            TextInput::NewFolder if valid_space_name(text) => {
                let folder = store.create_folder(&self.space_id, text);
                if let Ok(id) = &folder {
                    self.active_folder = Some(id.clone());
                    self.filter.clear();
                    self.moving_bookmark = None;
                }
                (folder.map(|_| ()), "create_folder")
            }
            TextInput::RenameFolder { id, .. } if valid_space_name(text) => (
                store.rename_folder(&self.space_id, id, text),
                "rename_folder",
            ),
            _ => {
                self.status = Some("bookmarks-invalid-title");
                return;
            }
        };
        self.after_write(result, operation);
    }

    fn row(&self, bookmark: &Bookmark, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let url = bookmark.url.clone();
        let title = bookmark.title.clone();
        let id = bookmark.id.clone();
        let rename_id = id.clone();
        let move_id = id.clone();
        let remove_id = id.clone();
        let space_id = self.space_id.clone();
        let browser = self.browser;
        div()
            .id(ElementId::Name(id.into()))
            .mx_4()
            .mb_1()
            .flex()
            .items_center()
            .gap_2()
            .bg(rgb(0x282c33))
            .rounded_md()
            .pr_2()
            .child(
                div()
                    .id("open-bookmark")
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .cursor_pointer()
                    .rounded_md()
                    .px_3()
                    .py_2()
                    .hover(|style| style.bg(rgb(0x333943)))
                    .child(
                        div()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(title.clone()),
                    )
                    .child(
                        div()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_sm()
                            .text_color(rgb(0xa6abb4))
                            .child(url.clone()),
                    )
                    .on_click(move |_, _, cx| {
                        let space_id = space_id.clone();
                        let url = url.clone();
                        cx.defer(move |cx| {
                            let _ = browser.update(cx, |shell, window, cx| {
                                if shell.navigate_in_space(
                                    &space_id,
                                    &url,
                                    SpaceNavigationTarget::NewTab,
                                    window,
                                ) {
                                    window.activate_window();
                                    cx.notify();
                                }
                            });
                        });
                    }),
            )
            .child(
                button("rename-bookmark", self.localization.text("space-rename")).on_click(
                    cx.listener(move |view, _, window, cx| {
                        view.text_input(
                            TextInput::Rename {
                                id: rename_id.clone(),
                                title: title.clone(),
                            },
                            window,
                            cx,
                        )
                    }),
                ),
            )
            .when(!self.folders.is_empty(), |row| {
                row.child(
                    button("move-bookmark", self.localization.text("bookmarks-move")).on_click(
                        cx.listener(move |view, _, _, cx| {
                            if view.moving_bookmark.as_ref() == Some(&move_id) {
                                view.moving_bookmark = None;
                            } else {
                                view.moving_bookmark = Some(move_id.clone());
                            }
                            cx.notify();
                        }),
                    ),
                )
            })
            .child(
                button(
                    "remove-bookmark",
                    self.localization.text("bookmarks-remove"),
                )
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.remove(&remove_id);
                    view.refresh_bar(cx);
                    cx.notify();
                })),
            )
    }
}

impl Render for BookmarksView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut layout = div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(0x202328))
            .text_color(rgb(0xe6e7e9));
        let show_filter = !self.filter.is_empty();
        let mut header = div().p_4().flex().items_center().gap_2().child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .text_size(px(20.))
                .child(heading(&self.localization, &self.space_name)),
        );
        if !self.read_failed {
            header =
                header.child(
                    button(
                        "search-bookmarks",
                        self.localization.text("bookmarks-search"),
                    )
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.text_input(TextInput::Search, window, cx)
                    })),
                );
        }
        if !self.read_failed {
            header = header.child(
                button(
                    "export-bookmarks",
                    self.localization.text("bookmarks-export"),
                )
                .on_click(cx.listener(|view, _, window, cx| view.export_html(window, cx))),
            );
        }
        if !self.read_failed {
            header = header.child(
                button(
                    "import-bookmarks",
                    self.localization.text("bookmarks-import"),
                )
                .on_click(cx.listener(|view, _, window, cx| view.import_file(window, cx))),
            );
        }
        layout = layout.child(header);
        if self.read_failed {
            return layout.child(message(self.localization.text("bookmarks-unavailable")));
        }

        layout = layout.child(folder_controls::render(self, cx));
        if let Some(status) = self.status {
            layout = layout.child(message(self.localization.text(status)));
        }
        if show_filter {
            layout = layout.child(
                div()
                    .px_4()
                    .pb_2()
                    .flex()
                    .gap_2()
                    .items_center()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(self.filter.clone()),
                    )
                    .child(
                        button(
                            "clear-bookmark-search",
                            self.localization.text("bookmarks-search-clear"),
                        )
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.filter.clear();
                            cx.notify();
                        })),
                    ),
            );
        }
        let query = self.filter.to_lowercase();
        let mut matches = self
            .bookmarks
            .iter()
            .filter(|bookmark| {
                if show_filter {
                    bookmark.title.to_lowercase().contains(&query)
                        || bookmark.url.to_lowercase().contains(&query)
                } else {
                    bookmark.folder_id == self.active_folder
                }
            })
            .peekable();
        if matches.peek().is_none() {
            return layout.child(message(self.localization.text(if show_filter {
                "bookmarks-no-results"
            } else if self.active_folder.is_some() {
                "bookmarks-folder-empty"
            } else {
                "bookmarks-empty"
            })));
        }
        layout.child(
            div()
                .id("bookmark-list")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .children(matches.map(|bookmark| self.row(bookmark, cx))),
        )
    }
}

fn message(text: String) -> Div {
    div()
        .px_4()
        .pb_2()
        .text_sm()
        .text_color(rgb(0xa6abb4))
        .child(text)
}

fn button(id: impl Into<ElementId>, text: String) -> Stateful<Div> {
    div()
        .id(id)
        .px_3()
        .py_1()
        .flex_shrink_0()
        .rounded_md()
        .bg(rgb(0x30353d))
        .hover(|style| style.bg(rgb(0x3c424c)))
        .cursor_pointer()
        .text_sm()
        .child(text)
}
