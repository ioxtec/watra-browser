use super::{BrowserShell, chrome::Tooltip};
use crate::renderer_host::PdfStep;
use gpui::{prelude::*, *};
use std::rc::Rc;

pub(super) fn render(shell: &BrowserShell, cx: &mut Context<BrowserShell>) -> Vec<Stateful<Div>> {
    let palette = shell.chrome();
    shell
        .renderer
        .pdf_cards(&shell.space_id)
        .into_iter()
        .filter_map(|(id, card)| {
            let progress = card.progress;
            let tab = shell.tabs.iter().find(|tab| tab.id == id)?;
            let document: Rc<str> = Rc::from(card.document);
            Some(
                div()
                    .id(("sidebar-pdf", id))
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
                            .flex()
                            .items_center()
                            .gap(px(3.))
                            .child(
                                div()
                                    .flex_1()
                                    .text_size(px(11.))
                                    .text_color(rgb(palette.muted))
                                    .child(format!(
                                        "{} {} / {}",
                                        shell.localization.text("pdf-page"),
                                        progress.page,
                                        progress.total
                                    )),
                            )
                            .child(page_button(
                                id,
                                document.clone(),
                                PdfStep::Previous,
                                progress.page > 1,
                                shell,
                                cx,
                            ))
                            .child(page_button(
                                id,
                                document,
                                PdfStep::Next,
                                progress.page < progress.total,
                                shell,
                                cx,
                            )),
                    ),
            )
        })
        .collect()
}

fn page_button(
    tab: u64,
    document: Rc<str>,
    step: PdfStep,
    enabled: bool,
    shell: &BrowserShell,
    cx: &mut Context<BrowserShell>,
) -> Stateful<Div> {
    let (label, glyph) = match step {
        PdfStep::Previous => ("pdf-previous-page", "‹"),
        PdfStep::Next => ("pdf-next-page", "›"),
    };
    let palette = shell.chrome();
    let tooltip = shell.localization.text(label);
    div()
        .id(label)
        .flex()
        .items_center()
        .justify_center()
        .size(px(23.))
        .flex_shrink_0()
        .rounded(px(5.))
        .text_color(rgb(if enabled { palette.text } else { palette.muted }))
        .when(enabled, |button| {
            button
                .cursor_pointer()
                .hover(|style| style.bg(rgba(palette.pressed)))
                .tooltip(move |_, cx| cx.new(|_| Tooltip(tooltip.clone(), palette)).into())
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |shell, _, _, cx| {
                        shell
                            .renderer
                            .step_pdf(&shell.space_id, tab, &document, step);
                        cx.stop_propagation();
                    }),
                )
        })
        .child(glyph)
}
