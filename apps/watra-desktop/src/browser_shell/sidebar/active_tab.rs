use crate::browser_shell::{
    BrowserShell,
    chrome::{self, Icon, Tooltip},
};
use gpui::{prelude::*, *};
use std::{cell::Cell, rc::Rc};

#[derive(Default)]
pub(in crate::browser_shell) struct TabListScroll {
    pub(super) handle: ScrollHandle,
    reveal: Rc<Cell<Option<(u64, Pixels)>>>,
}

impl TabListScroll {
    pub(super) fn measure_active_tab(&self, id: u64) -> impl IntoElement + use<> {
        let handle = self.handle.clone();
        let reveal = self.reveal.clone();
        canvas(
            move |bounds, window, _| {
                let offset = handle.offset().y;
                let target =
                    reveal_offset(bounds, handle.bounds(), offset).map(|offset| (id, offset));
                let old = reveal.replace(target);
                if old.map(|(id, _)| id) != target.map(|(id, _)| id) {
                    window.request_animation_frame();
                }
            },
            |_, _, _, _| (),
        )
        .absolute()
        .inset_0()
    }
}

pub(super) fn button(
    shell: &BrowserShell,
    cx: &mut Context<BrowserShell>,
) -> Option<Stateful<Div>> {
    let palette = shell.chrome();
    let (id, _) = shell.tab_list_scroll.reveal.get()?;
    if id != shell.active_tab {
        return None;
    }
    let tab = shell.tabs.iter().find(|tab| tab.id == id)?;
    let title = format!(
        "{} · {}",
        shell.localization.text("reveal-active-tab"),
        tab.title
    );
    let accent = rgb(shell.chrome_accent());
    let favicon = shell.favicons.borrow().get(&id).cloned();
    let icon = match favicon {
        Some(image) => img(image).size(px(16.)).rounded(px(3.)).into_any_element(),
        None => chrome::icon(Icon::Tab, accent).into_any_element(),
    };
    Some(
        div()
            .id("reveal-active-tab")
            .size(px(28.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(7.))
            .bg(chrome::tint(shell.appearance.accent(), 0.12))
            .hover(|style| style.bg(rgba(palette.hover)))
            .cursor_pointer()
            .tooltip(move |_, cx| cx.new(|_| Tooltip(title.clone(), palette)).into())
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |shell, _, _, cx| {
                    if let Some((measured_tab, offset)) = shell.tab_list_scroll.reveal.get()
                        && measured_tab == id
                        && id == shell.active_tab
                    {
                        shell
                            .tab_list_scroll
                            .handle
                            .set_offset(point(px(0.), offset));
                        cx.stop_propagation();
                        cx.notify();
                    }
                }),
            )
            .child(icon),
    )
}

fn reveal_offset(row: Bounds<Pixels>, viewport: Bounds<Pixels>, offset: Pixels) -> Option<Pixels> {
    if viewport.size.height <= px(0.) {
        return None;
    }
    if row.bottom() <= viewport.top() {
        Some(offset + viewport.top() - row.top())
    } else if row.top() >= viewport.bottom() {
        Some(offset + viewport.bottom() - row.bottom())
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::reveal_offset;
    use gpui::{Bounds, point, px, size};

    #[test]
    fn reveal_scrolls_only_when_the_active_tab_is_fully_outside_the_list() {
        let row = |top| Bounds::new(point(px(0.), px(top)), size(px(100.), px(30.)));
        let viewport = Bounds::new(point(px(0.), px(100.)), size(px(100.), px(200.)));
        assert_eq!(reveal_offset(row(50.), viewport, px(-90.)), Some(px(-40.)));
        assert_eq!(
            reveal_offset(row(305.), viewport, px(-90.)),
            Some(px(-125.))
        );
        assert_eq!(reveal_offset(row(90.), viewport, px(-90.)), None);
        assert_eq!(reveal_offset(row(290.), viewport, px(-90.)), None);
    }
}
