use super::{BookmarksView, TextInput, button};
use gpui::{prelude::*, *};

pub(super) fn render(view: &BookmarksView, cx: &mut Context<BookmarksView>) -> Div {
    let move_menu = view.moving_bookmark.as_ref().and_then(|id| {
        let bookmark = view.bookmarks.iter().find(|bookmark| bookmark.id == *id)?;
        Some(
            div()
                .id("bookmark-folder-destinations")
                .mx_4()
                .mb_2()
                .p_2()
                .max_h(px(128.))
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap_1()
                .border_1()
                .border_color(rgb(0x454c57))
                .rounded_md()
                .child(
                    div()
                        .text_sm()
                        .child(view.localization.text("bookmarks-move-to")),
                )
                .when(bookmark.folder_id.is_some(), |menu| {
                    menu.child(destination(
                        ("bookmark-move-root", 0),
                        view.localization.text("bookmarks-folder-root"),
                        id,
                        None,
                        cx,
                    ))
                })
                .children(
                    view.folders
                        .iter()
                        .enumerate()
                        .filter(|(_, folder)| bookmark.folder_id.as_ref() != Some(&folder.id))
                        .map(|(index, folder)| {
                            destination(
                                ("bookmark-move-folder", index),
                                folder.name.clone(),
                                id,
                                Some(folder.id.clone()),
                                cx,
                            )
                        }),
                ),
        )
    });
    let selected = view
        .active_folder
        .as_ref()
        .and_then(|id| view.folders.iter().find(|folder| folder.id == *id));
    let folders = div()
        .id("bookmark-folder-selector")
        .flex()
        .flex_1()
        .min_w_0()
        .gap_1()
        .overflow_x_scroll()
        .child(folder_button(
            ("bookmark-folder", 0),
            view.localization.text("bookmarks-folder-root"),
            None,
            selected.is_none(),
            cx,
        ))
        .children(view.folders.iter().enumerate().map(|(index, folder)| {
            folder_button(
                ("bookmark-folder", index + 1),
                folder.name.clone(),
                Some(folder.id.clone()),
                view.active_folder.as_ref() == Some(&folder.id),
                cx,
            )
        }));

    let mut toolbar = div()
        .px_4()
        .pb_2()
        .flex()
        .gap_2()
        .items_center()
        .child(folders)
        .child(
            button(
                "bookmark-new-folder",
                view.localization.text("bookmarks-folder-new"),
            )
            .on_click(cx.listener(|view, _, window, cx| {
                view.text_input(TextInput::NewFolder, window, cx);
            })),
        );
    if let Some(folder) = selected {
        let rename_id = folder.id.clone();
        let rename_name = folder.name.clone();
        let remove_id = folder.id.clone();
        toolbar = toolbar
            .child(
                button(
                    "bookmark-rename-folder",
                    view.localization.text("space-rename"),
                )
                .on_click(cx.listener(move |view, _, window, cx| {
                    view.text_input(
                        TextInput::RenameFolder {
                            id: rename_id.clone(),
                            name: rename_name.clone(),
                        },
                        window,
                        cx,
                    )
                })),
            )
            .child(
                button(
                    "bookmark-remove-folder",
                    view.localization.text("bookmarks-folder-remove"),
                )
                .on_click(cx.listener(move |view, _, _, cx| {
                    if let Some(store) = view.store.as_deref() {
                        view.after_write(
                            store.remove_folder(&view.space_id, &remove_id),
                            "remove_folder",
                        );
                        view.moving_bookmark = None;
                        view.refresh_bar(cx);
                        cx.notify();
                    }
                })),
            );
    }
    div().flex().flex_col().child(toolbar).children(move_menu)
}

fn folder_button(
    key: (&'static str, usize),
    title: String,
    folder: Option<String>,
    selected: bool,
    cx: &mut Context<BookmarksView>,
) -> Stateful<Div> {
    button(key, title)
        .max_w(px(144.))
        .whitespace_nowrap()
        .overflow_hidden()
        .text_ellipsis()
        .when(selected, |button| button.bg(rgb(0x4d5663)))
        .on_click(cx.listener(move |view, _, _, cx| {
            view.active_folder = folder.clone();
            view.moving_bookmark = None;
            view.filter.clear();
            cx.notify();
        }))
}

fn destination(
    key: (&'static str, usize),
    title: String,
    id: &str,
    folder: Option<String>,
    cx: &mut Context<BookmarksView>,
) -> Stateful<Div> {
    let id = id.to_owned();
    button(key, title)
        .whitespace_nowrap()
        .overflow_hidden()
        .text_ellipsis()
        .on_click(cx.listener(move |view, _, _, cx| {
            if let Some(store) = view.store.as_deref() {
                view.after_write(
                    store.move_bookmark(&view.space_id, &id, folder.as_deref()),
                    "move",
                );
                view.moving_bookmark = None;
                view.refresh_bar(cx);
                cx.notify();
            }
        }))
}
