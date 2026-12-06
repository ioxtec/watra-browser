use crate::{browser_shell::BrowserShell, localization::Localization};
use gpui::{prelude::*, *};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct DownloadId {
    pub(crate) tab: u64,
    pub(crate) item: u32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum DownloadState {
    Choosing,
    Transferring,
    Complete,
    Canceled,
    Failed,
}

impl DownloadState {
    pub(crate) fn active(self) -> bool {
        matches!(self, Self::Choosing | Self::Transferring)
    }

    fn label(self) -> &'static str {
        match self {
            Self::Choosing => "downloads-choosing",
            Self::Transferring => "downloads-transferring",
            Self::Complete => "downloads-complete",
            Self::Canceled => "downloads-canceled",
            Self::Failed => "downloads-failed",
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct DownloadRow {
    pub(crate) id: DownloadId,
    pub(crate) name: String,
    pub(crate) state: DownloadState,
    pub(crate) received: u64,
    pub(crate) total: Option<u64>,
    pub(crate) can_cancel: bool,
}

impl DownloadRow {
    fn status(&self, localization: &Localization) -> String {
        let status = localization.text(self.state.label());
        if self.state != DownloadState::Transferring {
            return status;
        }
        let Some(total) = self.total else {
            return status;
        };
        let progress = (u128::from(self.received) * 100 / u128::from(total)).min(100);
        format!("{status} · {progress}%")
    }
}

pub(crate) fn open(browser_window: WindowHandle<BrowserShell>, cx: &mut App) {
    let Ok((space, name)) = browser_window.read_with(cx, |shell, _| {
        (
            shell.active_space_id().to_owned(),
            shell.active_space_name().to_owned(),
        )
    }) else {
        return;
    };
    let existing = cx
        .windows()
        .into_iter()
        .filter_map(|window| window.downcast::<DownloadView>())
        .find(|window| {
            window
                .read_with(cx, |view, _| view.space == space)
                .unwrap_or(false)
        });
    if let Some(window) = existing {
        let _ = window.update(cx, |_, window, _| window.activate_window());
        return;
    }
    let Ok(browser) = browser_window.entity(cx) else {
        return;
    };
    let localization = Localization::from_system();
    let window_title = title(&localization, &name);
    let _ = cx.open_window(
        WindowOptions {
            titlebar: Some(TitlebarOptions {
                title: Some(window_title.into()),
                ..Default::default()
            }),
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(540.), px(420.)),
                cx,
            ))),
            ..Default::default()
        },
        move |window, cx| {
            cx.new(|cx: &mut Context<DownloadView>| {
                let subscription = cx.observe_in(&browser, window, |view, browser, window, cx| {
                    let Some(name) = browser.read(cx).name_of_space(&view.space) else {
                        window.remove_window();
                        return;
                    };
                    if view.name != name {
                        view.name = name.to_owned();
                        window.set_window_title(&title(&view.localization, name));
                    }
                    cx.notify();
                });
                DownloadView {
                    browser_window,
                    space,
                    name,
                    localization,
                    _subscription: subscription,
                }
            })
        },
    );
}

fn title(localization: &Localization, name: &str) -> String {
    format!("{} · {name}", localization.text("downloads-title"))
}

struct DownloadView {
    browser_window: WindowHandle<BrowserShell>,
    space: String,
    name: String,
    localization: Localization,
    _subscription: Subscription,
}

impl Render for DownloadView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = self
            .browser_window
            .read_with(cx, |shell, _| shell.download_rows(&self.space))
            .unwrap_or_default();
        let mut list = div()
            .id("space-downloads")
            .size_full()
            .overflow_y_scroll()
            .bg(rgb(0x202328))
            .text_color(rgb(0xe6e7e9))
            .p_4();
        if rows.is_empty() {
            return list.child(
                div()
                    .text_color(rgb(0xa6abb4))
                    .child(self.localization.text("downloads-empty")),
            );
        }
        for row in rows {
            let status = row.status(&self.localization);
            let id = row.id;
            list = list.child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .px_3()
                    .py_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(div().text_ellipsis().child(row.name))
                            .child(div().text_sm().text_color(rgb(0xa6abb4)).child(status)),
                    )
                    .when(row.can_cancel, |entry| {
                        entry.child(
                            div()
                                .id(SharedString::from(format!(
                                    "cancel-download-{}-{}",
                                    id.tab, id.item
                                )))
                                .rounded_md()
                                .px_3()
                                .py_1()
                                .bg(rgb(0x30353d))
                                .hover(|style| style.bg(rgb(0x353a42)))
                                .cursor_pointer()
                                .child(self.localization.text("downloads-cancel"))
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    let browser = view.browser_window;
                                    let space = view.space.clone();
                                    cx.defer(move |cx| {
                                        let _ = browser.update(cx, |shell, _, _| {
                                            shell.cancel_download(&space, id)
                                        });
                                    });
                                })),
                        )
                    }),
            );
        }
        list
    }
}
