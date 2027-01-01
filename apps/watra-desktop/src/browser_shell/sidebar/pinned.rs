use super::BrowserShell;
use crate::browser_shell::{
    chrome::{self, Icon},
    tab_hover,
};
use gpui::{prelude::*, *};

pub(super) fn render(
    shell: &BrowserShell,
    width: f32,
    cx: &mut Context<BrowserShell>,
) -> Option<impl IntoElement> {
    let palette = shell.chrome();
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
    let accent = Hsla::from(rgb(shell.appearance.accent()));
    let icon_color = rgb(shell.chrome_accent());
    let mut grid = div()
        .id("pinned-tabs")
        .flex()
        .flex_wrap()
        .flex_shrink_0()
        .gap(px(GAP))
        .pb(px(8.))
        .mb(px(4.))
        .border_b_1()
        .border_color(rgba(palette.line));
    for tab in tabs {
        let id = tab.id;
        let active = id == shell.active_tab;
        let can_return = active && shell.show_pinned_return();
        let media = super::media::toggle(shell, id, cx);
        let has_media = media.is_some();
        let icon = if can_return {
            chrome::icon(Icon::Back, icon_color).into_any_element()
        } else {
            let favicon = shell.favicons.borrow().get(&id).cloned();
            match favicon {
                Some(image) => img(image)
                    .size(px(if has_media { 16. } else { 17. }))
                    .into_any_element(),
                None => chrome::icon(Icon::Pin, icon_color).into_any_element(),
            }
        };
        let tile = div()
            .id(ElementId::Name(format!("pinned-tab-{id}").into()))
            .w(px(if has_media && tab.audio_muted {
                tile_width.max(66.)
            } else {
                tile_width
            }))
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
                rgba(palette.line).into()
            })
            .bg(if active {
                accent.opacity(0.155)
            } else {
                chrome::tint(palette.overlay, 0.035)
            })
            .hover(|style| style.bg(rgba(palette.hover)))
            .active(|style| style.bg(rgba(palette.pressed)))
            .cursor_pointer()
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
            .children(media)
            .when(tab.audio_muted, |tile| {
                tile.child(
                    super::unmute_button(shell, id, cx).when(!has_media, |button| {
                        button
                            .absolute()
                            .right(px(1.))
                            .bottom(px(1.))
                            .size(px(19.))
                            .bg(rgb(shell.chrome_background()))
                    }),
                )
            })
            .when(active, |tile| {
                tile.child(shell.tab_list_scroll.measure_active_tab(id))
            });
        grid = grid.child(tab_hover::attach(
            tile,
            shell,
            tab_hover::Target::Tab(id),
            cx,
        ));
    }
    Some(grid)
}
