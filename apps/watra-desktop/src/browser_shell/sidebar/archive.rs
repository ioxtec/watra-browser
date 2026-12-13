use crate::browser_shell::{BrowserShell, chrome::Tooltip};
use gpui::{prelude::*, *};

pub(super) fn render(
    shell: &BrowserShell,
    cx: &mut Context<BrowserShell>,
) -> Option<impl IntoElement + use<>> {
    let palette = shell.chrome();
    if shell.archived_tabs.is_empty() {
        return None;
    }

    let space_id = shell.space_id.clone();
    let heading = shell.localization.text("tab-archive-title");
    Some(
        div()
            .my_1()
            .pt_1()
            .border_t_1()
            .border_color(rgba(palette.line))
            .flex()
            .flex_col()
            .child(
                row(
                    palette,
                    "archive-toggle",
                    shell.roomy_tabs,
                    shell.large_tab_labels,
                )
                .child(if shell.archive_open { "▾" } else { "▸" })
                .child(format!("{heading} ({})", shell.archived_tabs.len()))
                .on_click(cx.listener(move |shell, _, _, cx| {
                    if shell.space_id == space_id {
                        shell.archive_open = !shell.archive_open;
                        cx.notify();
                    }
                })),
            )
            .when(shell.archive_open, |section| {
                section.children(shell.archived_tabs.iter().map(|tab| {
                    let tab_id = tab.id.clone();
                    let space_id = shell.space_id.clone();
                    let tooltip = format!(
                        "{} · {}",
                        shell.localization.text("tab-archive-restore"),
                        tab.url
                    );
                    let id = SharedString::from(format!("archive-restore-{tab_id}"));
                    row(palette, id, shell.roomy_tabs, shell.large_tab_labels)
                        .pl_4()
                        .tooltip(move |_, cx| cx.new(|_| Tooltip(tooltip.clone(), palette)).into())
                        .child(
                            div()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .child(tab.title.clone()),
                        )
                        .on_click(cx.listener(move |shell, _, window, cx| {
                            if shell.space_id == space_id {
                                shell.restore_archived_tab(&tab_id, window);
                                cx.notify();
                            }
                        }))
                }))
            }),
    )
}

fn row(
    palette: crate::chrome_theme::ChromePalette,
    id: impl Into<ElementId>,
    roomy: bool,
    large_labels: bool,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .gap_2()
        .min_h(px(if roomy { 36. } else { 29. }))
        .px_2()
        .rounded_md()
        .text_sm()
        .when(large_labels, |row| row.text_size(px(16.)))
        .text_color(rgb(palette.muted))
        .cursor_pointer()
        .hover(|style| style.bg(rgba(palette.hover)).text_color(rgb(palette.text)))
}
