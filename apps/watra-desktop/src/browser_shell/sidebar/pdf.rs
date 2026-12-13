use super::{BrowserShell, chrome};
use gpui::{prelude::*, *};

pub(super) fn render(shell: &BrowserShell) -> Vec<Stateful<Div>> {
    shell
        .renderer
        .pdf_cards(&shell.space_id)
        .into_iter()
        .filter_map(|(id, progress)| {
            let tab = shell.tabs.iter().find(|tab| tab.id == id)?;
            Some(
                div()
                    .id(("sidebar-pdf", id))
                    .mb(px(6.))
                    .p(px(8.))
                    .rounded(px(9.))
                    .border_1()
                    .border_color(rgba(chrome::LINE))
                    .bg(rgba(chrome::HOVER))
                    .flex_shrink_0()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(chrome::TEXT))
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .overflow_hidden()
                            .child(tab.title.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgb(chrome::MUTED))
                            .child(format!(
                                "{} {} / {}",
                                shell.localization.text("pdf-page"),
                                progress.page,
                                progress.total
                            )),
                    ),
            )
        })
        .collect()
}
