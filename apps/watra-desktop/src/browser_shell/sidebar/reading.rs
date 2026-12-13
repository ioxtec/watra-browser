use super::BrowserShell;
use gpui::{prelude::*, *};

pub(super) fn render(shell: &BrowserShell) -> Vec<Stateful<Div>> {
    let palette = shell.chrome();
    shell
        .renderer
        .article_progress(&shell.space_id)
        .into_iter()
        .filter_map(|(id, progress)| {
            let tab = shell.tabs.iter().find(|tab| tab.id == id)?;
            Some(
                div()
                    .id(("sidebar-reading", id))
                    .mb(px(6.))
                    .p(px(8.))
                    .rounded(px(9.))
                    .border_1()
                    .border_color(rgba(palette.line))
                    .bg(rgba(palette.hover))
                    .flex_shrink_0()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(palette.text))
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .overflow_hidden()
                            .child(tab.title.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgb(palette.muted))
                            .child(format!(
                                "{} {progress}%",
                                shell.localization.text("reading-progress")
                            )),
                    ),
            )
        })
        .collect()
}
