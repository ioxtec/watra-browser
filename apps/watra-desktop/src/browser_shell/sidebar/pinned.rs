use super::BrowserShell;
use gpui::{prelude::*, *};

pub(super) struct Tooltip(pub(super) String);

impl Render for Tooltip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_2()
            .py_1()
            .rounded_md()
            .bg(rgb(0x292d33))
            .border_1()
            .border_color(rgb(0x505762))
            .text_sm()
            .text_color(rgb(0xe6e7e9))
            .child(self.0.clone())
    }
}

/// Fixed size tiles flow into another row as the sidebar narrows.
pub(super) fn render(shell: &BrowserShell, cx: &mut Context<BrowserShell>) -> impl IntoElement {
    let mut grid = div().id("pinned-tabs").flex().flex_wrap().gap_1();
    for tab in shell.tabs.iter().filter(|tab| tab.pinned_url.is_some()) {
        let id = tab.id;
        let active = id == shell.active_tab;
        let favicon = shell.favicons.borrow().get(&id).cloned();
        let tooltip = format!(
            "{} · {}",
            tab.title,
            shell.localization.text("unpin-tab-hint")
        );
        grid = grid.child(
            div()
                .id(ElementId::Name(format!("pinned-tab-{id}").into()))
                .size(px(40.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(8.))
                .border_1()
                .border_color(rgb(if active { 0x9d704e } else { 0x454a50 }))
                .bg(rgb(if active { 0x45404a } else { 0x34373d }))
                .hover(|style| style.bg(rgb(0x50535a)))
                .cursor_pointer()
                .tooltip(move |_, cx| cx.new(|_| Tooltip(tooltip.clone())).into())
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |shell, _, window, cx| {
                        shell.activate_tab(id, window);
                        cx.notify();
                    }),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |shell, _, _, cx| {
                        cx.stop_propagation();
                        shell.unpin_tab(id);
                        cx.notify();
                    }),
                )
                .child(
                    div()
                        .size(px(20.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .overflow_hidden()
                        .when_some(favicon, |tile, icon| tile.child(img(icon).size(px(20.))))
                        .when(!shell.favicons.borrow().contains_key(&id), |tile| {
                            tile.text_color(rgb(0xc7ccd3)).child("◉")
                        }),
                ),
        );
    }
    grid
}
