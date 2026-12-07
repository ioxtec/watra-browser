use super::{BrowserCore, BrowserShell};
use crate::{
    address_layout::{HorizontalBounds, PAGE_INSET, PAGE_RADIUS},
    renderer_host::PeekEvent,
};
use gpui::{prelude::*, *};
use raw_window_handle::HasWindowHandle;
use watra_engine_api::BrowserEngine;

const SIDE_INSET: f32 = 16.;
const HEADER_HEIGHT: f32 = 42.;
const PEEK_BOTTOM: f32 = PAGE_INSET + 12.;

pub(crate) struct Peek {
    session: BrowserCore<Box<dyn BrowserEngine>>,
    initial_url: String,
    available: bool,
}

impl Peek {
    fn current_url(&self) -> Option<url::Url> {
        let current = self.session.snapshot().url;
        crate::address_input::web_url_without_user_info(
            current.as_deref().unwrap_or(&self.initial_url),
        )
    }
}

pub(crate) fn surface_bounds(
    page: HorizontalBounds,
    page_top: f32,
) -> (HorizontalBounds, f32, f32) {
    (
        HorizontalBounds {
            left: page.left + SIDE_INSET,
            width: (page.width - SIDE_INSET * 2.).max(1.),
        },
        page_top + HEADER_HEIGHT,
        PEEK_BOTTOM,
    )
}

impl BrowserShell {
    pub(crate) fn open_peek(&mut self, opener: u64, url: &str, window: &Window) {
        if self.peek.is_some()
            || self.tab_switcher.is_some()
            || self.active_tab != opener
            || self.active_renderer_stopped()
        {
            return;
        }
        let Some(url) = crate::address_input::web_url_without_user_info(url) else {
            return;
        };
        let Ok(handle) = HasWindowHandle::window_handle(window) else {
            return;
        };
        self.dismiss_address_editor();
        let Some(engine) = self.renderer.open_peek(
            handle.as_raw(),
            self.renderer_layout(window),
            &self.space_id,
            url.as_str(),
        ) else {
            return;
        };
        self.peek = Some(Peek {
            session: BrowserCore::new(engine),
            initial_url: url.into(),
            available: true,
        });
    }

    pub(crate) fn dismiss_peek(&mut self) -> bool {
        if self.peek.take().is_none() {
            return false;
        }
        self.renderer.close_peek(!self.active_renderer_stopped());
        self.show_active_tab();
        true
    }

    pub(super) fn update_peek_events(&mut self) -> bool {
        let mut redraw = false;
        for event in self.renderer.drain_peek_events() {
            let Some(peek) = &mut self.peek else {
                break;
            };
            match event {
                PeekEvent::Cancel => return self.dismiss_peek(),
                PeekEvent::RendererAvailability(available) => {
                    peek.available = available;
                    self.renderer.set_peek_visible(available);
                }
                PeekEvent::AddressChanged => {}
            }
            redraw = true;
        }
        redraw
    }
}

pub(super) fn render(shell: &BrowserShell, cx: &mut Context<BrowserShell>) -> Option<Div> {
    let palette = shell.chrome();
    let peek = shell.peek.as_ref()?;
    let target = peek.current_url();
    let title = super::address_display::location_label(
        target
            .as_ref()
            .map_or(peek.initial_url.as_str(), url::Url::as_str),
    );
    let open = shell.localization.text("peek-open-as-tab");
    let close = shell.localization.text("peek-close");
    let line = rgba(palette.line);
    Some(
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .px(px(PAGE_INSET + SIDE_INSET))
            .pb(px(PEEK_BOTTOM))
            .child(
                div()
                    .h(px(HEADER_HEIGHT))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_sm()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .child(title),
                    )
                    .when(target.is_some(), |header| {
                        header.child(button(palette, "peek-open-tab", open).on_click(cx.listener(
                            |shell, _, window, cx| {
                                if let Some(url) = shell.peek.as_ref().and_then(Peek::current_url) {
                                    shell.create_tab_at(window, Some(url.as_str()));
                                    cx.notify();
                                }
                            },
                        )))
                    })
                    .child(button(palette, "peek-close", close).on_click(cx.listener(
                        |shell, _, _, cx| {
                            if shell.dismiss_peek() {
                                cx.notify();
                            }
                        },
                    ))),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .rounded(px(PAGE_RADIUS))
                    .border_1()
                    .border_color(line)
                    .when(!peek.available, |page| {
                        page.flex()
                            .flex_col()
                            .items_center()
                            .justify_center()
                            .gap_2()
                            .child(shell.localization.text("page-renderer-stopped"))
                            .child(
                                button(
                                    palette,
                                    "peek-reload",
                                    shell.localization.text("toolbar-reload"),
                                )
                                .on_click(cx.listener(
                                    |shell, _, _, _| {
                                        if let Some(peek) = &mut shell.peek {
                                            let _ = peek.session.reload();
                                        }
                                    },
                                )),
                            )
                    }),
            ),
    )
}

fn button(
    palette: crate::chrome_theme::ChromePalette,
    id: &'static str,
    label: String,
) -> Stateful<Div> {
    div()
        .id(id)
        .py_1()
        .px_2()
        .text_sm()
        .rounded_md()
        .border_1()
        .border_color(rgba(palette.line))
        .hover(|style| style.bg(rgba(palette.hover)))
        .cursor_pointer()
        .child(label)
}
