use crate::browser_shell::{
    BrowserShell,
    chrome::{self, Tooltip},
};
use gpui::{prelude::*, *};

pub(super) fn render(
    shell: &BrowserShell,
    cx: &mut Context<BrowserShell>,
) -> Option<impl IntoElement + use<>> {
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
            .border_color(rgba(chrome::LINE))
            .flex()
            .flex_col()
            .child(
                row("archive-toggle", shell.roomy_tabs)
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
                    row(id, shell.roomy_tabs)
                        .pl_4()
                        .tooltip(move |_, cx| cx.new(|_| Tooltip(tooltip.clone())).into())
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

fn row(id: impl Into<ElementId>, roomy: bool) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .gap_2()
        .min_h(px(if roomy { 36. } else { 29. }))
        .px_2()
        .rounded_md()
        .text_sm()
        .when(roomy, |row| row.text_size(px(16.)))
        .text_color(rgb(chrome::MUTED))
        .cursor_pointer()
        .hover(|style| style.bg(rgba(chrome::HOVER)).text_color(rgb(chrome::TEXT)))
}
