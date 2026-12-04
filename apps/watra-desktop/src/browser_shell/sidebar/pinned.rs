use super::BrowserShell;
use crate::browser_shell::chrome::{self, Icon, Tooltip};
use gpui::{prelude::*, *};

pub(super) fn render(
    shell: &BrowserShell,
    width: f32,
    cx: &mut Context<BrowserShell>,
) -> Option<impl IntoElement> {
    const GAP: f32 = 5.;
    const MIN_TILE_WIDTH: f32 = 40.;
    let columns = ((width + GAP) / (MIN_TILE_WIDTH + GAP)).floor().max(1.);
    let tile_width = ((width + GAP) / columns - GAP).floor();
    let mut tabs = shell
        .tabs
        .iter()
        .filter(|tab| tab.pinned_url.is_some())
        .peekable();
    tabs.peek()?;
    let accent = Hsla::from(rgb(shell.appearance.theme.accent()));
    let mut grid = div()
        .id("pinned-tabs")
        .flex()
        .flex_wrap()
        .flex_shrink_0()
        .gap(px(GAP))
        .pb(px(8.))
        .mb(px(4.))
        .border_b_1()
        .border_color(rgba(chrome::LINE));
    for tab in tabs {
        let id = tab.id;
        let active = id == shell.active_tab;
        let can_return = active && shell.pinned_address_to_restore().is_some();
        let (icon, tooltip) = if can_return {
            (
                chrome::icon(Icon::Back, accent).into_any_element(),
                shell.localization.text("return-to-pinned-address"),
            )
        } else {
            let favicon = shell.favicons.borrow().get(&id).cloned();
            let icon = match favicon {
                Some(image) => img(image).size(px(17.)).into_any_element(),
                None => chrome::icon(Icon::Pin, accent).into_any_element(),
            };
            let tooltip = format!(
                "{} · {}",
                tab.title,
                shell.localization.text("unpin-tab-hint")
            );
            (icon, tooltip)
        };
        grid = grid.child(
            div()
                .id(ElementId::Name(format!("pinned-tab-{id}").into()))
                .w(px(tile_width))
                .h(px(36.))
                .relative()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(9.))
                .border_1()
                .border_color(if active {
                    accent.opacity(0.27)
                } else {
                    rgba(chrome::LINE).into()
                })
                .bg(if active {
                    accent.opacity(0.155)
                } else {
                    chrome::tint(0xffffff, 0.035)
                })
                .hover(|style| style.bg(rgba(chrome::HOVER)))
                .active(|style| style.bg(rgba(chrome::PRESSED)))
                .cursor_pointer()
                .tooltip(move |_, cx| cx.new(|_| Tooltip(tooltip.clone())).into())
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |shell, _, window, cx| {
                        if can_return && shell.active_tab == id {
                            shell.return_to_pinned_address(window);
                        } else {
                            shell.activate_tab(id, window);
                        }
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
                .child(icon)
                .when(tab.audio_muted, |tile| {
                    tile.child(
                        super::unmute_button(shell, id, cx)
                            .absolute()
                            .right(px(1.))
                            .bottom(px(1.))
                            .size(px(19.))
                            .bg(rgb(shell.appearance.theme.background())),
                    )
                })
                .when(active, |tile| {
                    tile.child(shell.tab_list_scroll.measure_active_tab(id))
                }),
        );
    }
    Some(grid)
}
