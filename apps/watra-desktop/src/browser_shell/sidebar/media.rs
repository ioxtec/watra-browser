use super::{BrowserShell, chrome::Tooltip};
use crate::media_playback::{MediaAction, MediaCard, MediaPlayback};
use gpui::{prelude::*, *};
use std::{cell::Cell, f32::consts::TAU, rc::Rc, time::Duration};

#[derive(Clone)]
struct Player {
    tab: u64,
    document: String,
    player: u32,
}

impl Player {
    fn control(&self, shell: &mut BrowserShell, action: MediaAction) {
        if shell.tabs.iter().any(|tab| tab.id == self.tab) {
            shell
                .renderer
                .control_media(self.tab, &self.document, self.player, action);
        }
    }
}

#[derive(Default)]
pub(in crate::browser_shell) struct MediaPanel {
    cards: Vec<(u64, MediaCard)>,
    selected: Option<u64>,
}

impl MediaPanel {
    pub(in crate::browser_shell) fn card(&self, id: u64) -> Option<&MediaCard> {
        self.cards
            .iter()
            .find(|(tab, _)| *tab == id)
            .map(|(_, card)| card)
    }

    pub(in crate::browser_shell) fn refresh(&mut self, cards: Vec<(u64, MediaCard)>) {
        // Keep the panel across tab switches, but never transfer it to a new document.
        if let Some(id) = self.selected {
            let previous = self.card(id);
            if !cards.iter().any(|(tab, card)| {
                *tab == id && previous.is_some_and(|old| old.context == card.context)
            }) {
                self.selected = None;
            }
        }
        self.cards = cards;
    }

    fn toggle(&mut self, id: u64) {
        self.selected = (self.selected != Some(id) && self.card(id).is_some()).then_some(id);
    }
}

pub(super) fn toggle(
    shell: &BrowserShell,
    id: u64,
    cx: &mut Context<BrowserShell>,
) -> Option<Stateful<Div>> {
    let card = shell.media_panel.card(id)?;
    let open = shell.media_panel.selected == Some(id) && shell.sidebar_open;
    let palette = shell.chrome();
    let label = shell
        .localization
        .text(if open { "media-hide" } else { "media-show" });
    Some(
        div()
            .id(("media-toggle", id))
            .size(px(22.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(6.))
            .when(open, |button| button.bg(rgba(palette.pressed)))
            .hover(|style| style.bg(rgba(palette.pressed)))
            .cursor_pointer()
            .tooltip(move |_, cx| cx.new(|_| Tooltip(label.clone(), palette)).into())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |shell, _, _, cx| {
                    cx.stop_propagation();
                    if !shell.sidebar_open {
                        shell.media_panel.selected = None;
                        shell.set_sidebar_open(true);
                    }
                    shell.media_panel.toggle(id);
                    cx.notify();
                }),
            )
            .child(playback_indicator(shell, id, card.playback.playing)),
    )
}

pub(super) fn render(
    shell: &BrowserShell,
    cx: &mut Context<BrowserShell>,
) -> Option<Stateful<Div>> {
    let id = shell.media_panel.selected?;
    let tab = shell.tabs.iter().find(|tab| tab.id == id)?;
    let card = shell.media_panel.card(id)?;
    Some(render_card(shell, tab, card, cx))
}

fn render_card(
    shell: &BrowserShell,
    tab: &super::super::BrowserTab,
    MediaCard {
        context,
        playback,
        title,
        artist,
        artwork,
    }: &MediaCard,
    cx: &mut Context<BrowserShell>,
) -> Stateful<Div> {
    let palette = shell.chrome();
    let player = Player {
        tab: tab.id,
        document: context.clone(),
        player: playback.player,
    };
    let (glyph, toggle_label) = if playback.playing {
        ("Ⅱ", "media-pause")
    } else {
        ("▶", "media-play")
    };

    div()
        .id(("sidebar-media", tab.id))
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
        .text_color(rgb(palette.text))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .when_some(artwork.clone(), |header, artwork| {
                    header.child(img(artwork).size(px(32.)).flex_shrink_0().rounded(px(4.)))
                })
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .text_size(px(12.))
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .overflow_hidden()
                                .child(title.clone().unwrap_or_else(|| tab.title.clone())),
                        )
                        .when_some(artist.clone(), |labels, artist| {
                            labels.child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(rgb(palette.muted))
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .overflow_hidden()
                                    .child(artist),
                            )
                        }),
                )
                .child(
                    div()
                        .id("hide-media-panel")
                        .size(px(22.))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(5.))
                        .cursor_pointer()
                        .hover(|style| style.bg(rgba(palette.pressed)))
                        .tooltip({
                            let label = shell.localization.text("media-hide");
                            move |_, cx| cx.new(|_| Tooltip(label.clone(), palette)).into()
                        })
                        .on_click(cx.listener(|shell, _, _, cx| {
                            shell.media_panel.selected = None;
                            cx.stop_propagation();
                            cx.notify();
                        }))
                        .child(super::chrome::icon(super::Icon::Close, rgb(palette.muted))),
                ),
        )
        .child(progress(shell, *playback, &player, cx))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(3.))
                .child(button(
                    "media-play-pause",
                    glyph,
                    shell.localization.text(toggle_label),
                    player.clone(),
                    MediaAction::PlayPause,
                    palette,
                    cx,
                ))
                .child(div().flex_1())
                .child(button(
                    "media-volume-down",
                    "−",
                    shell.localization.text("media-volume-down"),
                    player.clone(),
                    MediaAction::VolumeStep(-10),
                    palette,
                    cx,
                ))
                .child(
                    div()
                        .text_size(px(11.))
                        .child(format!("{}%", playback.volume)),
                )
                .child(button(
                    "media-volume-up",
                    "+",
                    shell.localization.text("media-volume-up"),
                    player,
                    MediaAction::VolumeStep(10),
                    palette,
                    cx,
                )),
        )
}

fn playback_indicator(shell: &BrowserShell, id: u64, playing: bool) -> AnyElement {
    let accent = rgb(if playing {
        shell.chrome_accent()
    } else {
        shell.chrome().muted
    });
    let indicator = div().flex().flex_none().items_end().gap(px(2.)).h(px(10.));
    let draw = move |indicator: Div, phase: f32| {
        indicator.children([0., 0.26, 0.62].map(|offset| {
            let height = 6. + ((phase + offset) * TAU).sin() * 3.;
            div().w(px(2.)).h(px(height)).rounded(px(1.)).bg(accent)
        }))
    };
    if !playing || shell.reduce_motion {
        return draw(indicator, 0.).into_any_element();
    }
    indicator
        .with_animation(
            ("media-playing-motion", id),
            Animation::new(Duration::from_millis(900)).repeat(),
            draw,
        )
        .into_any_element()
}

fn progress(
    shell: &BrowserShell,
    playback: MediaPlayback,
    player: &Player,
    cx: &mut Context<BrowserShell>,
) -> impl IntoElement {
    let palette = shell.chrome();
    let player = player.clone();
    let bounds = Rc::new(Cell::new(Bounds::<Pixels>::default()));
    let accent = rgb(shell.chrome_accent());
    let time = match playback.duration {
        Some(duration) => format!("{} / {}", timestamp(playback.elapsed), timestamp(duration)),
        None => timestamp(playback.elapsed),
    };
    div()
        .flex()
        .flex_col()
        .child(
            div()
                .text_size(px(10.))
                .text_color(rgb(palette.muted))
                .child(time),
        )
        .when_some(playback.duration, |row, duration| {
            let draw_bounds = bounds.clone();
            let fraction = (playback.elapsed as f32 / duration as f32).clamp(0., 1.);
            row.child(
                div()
                    .id("media-progress")
                    .h(px(10.))
                    .cursor_pointer()
                    .tooltip({
                        let label = shell.localization.text("media-seek");
                        move |_, cx| cx.new(|_| Tooltip(label.clone(), palette)).into()
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |shell, event: &MouseDownEvent, _, cx| {
                            let track = bounds.get();
                            if track.size.width > px(0.) {
                                let amount = (f32::from(event.position.x - track.left())
                                    / f32::from(track.size.width))
                                .clamp(0., 1.);
                                player.control(
                                    shell,
                                    MediaAction::Seek((f64::from(amount) * duration as f64) as u64),
                                );
                            }
                            cx.stop_propagation();
                        }),
                    )
                    .child(
                        canvas(
                            move |track, _, _| draw_bounds.set(track),
                            move |track, _, window, _| {
                                let bar = Bounds::new(
                                    point(track.left(), track.top() + px(3.)),
                                    size(track.size.width, px(3.)),
                                );
                                window.paint_quad(fill(bar, rgba(palette.pressed)));
                                let played = Bounds::new(
                                    bar.origin,
                                    size(bar.size.width * fraction, bar.size.height),
                                );
                                window.paint_quad(fill(played, accent));
                            },
                        )
                        .size_full(),
                    ),
            )
        })
}

fn button(
    id: &'static str,
    glyph: &'static str,
    label: String,
    player: Player,
    action: MediaAction,
    palette: crate::chrome_theme::ChromePalette,
    cx: &mut Context<BrowserShell>,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .size(px(23.))
        .rounded(px(5.))
        .cursor_pointer()
        .hover(|style| style.bg(rgba(palette.pressed)))
        .tooltip(move |_, cx| cx.new(|_| Tooltip(label.clone(), palette)).into())
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |shell, _, _, cx| {
                player.control(shell, action);
                cx.stop_propagation();
            }),
        )
        .child(glyph)
}

fn timestamp(seconds: u64) -> String {
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

#[cfg(test)]
mod tests {
    use super::{MediaCard, MediaPanel, MediaPlayback};

    fn card(context: &str, playing: bool) -> MediaCard {
        MediaCard {
            context: context.into(),
            playback: MediaPlayback {
                player: 1,
                playing,
                elapsed: 10,
                duration: Some(60),
                volume: 75,
            },
            title: None,
            artist: None,
            artwork: None,
        }
    }

    #[test]
    fn panel_is_opt_in_and_follows_the_selected_tab_through_pause() {
        let mut panel = MediaPanel::default();
        panel.refresh(vec![(1, card("a", true)), (2, card("b", true))]);
        assert_eq!(panel.selected, None);
        panel.toggle(1);
        panel.refresh(vec![(2, card("b", true)), (1, card("a", false))]);
        assert_eq!(panel.selected, Some(1));
        panel.toggle(2);
        assert_eq!(panel.selected, Some(2));
        panel.toggle(2);
        assert_eq!(panel.selected, None);
        assert!(panel.card(2).unwrap().playback.playing);
    }

    #[test]
    fn panel_closes_when_the_source_leaves_the_space_or_navigates() {
        let mut panel = MediaPanel::default();
        panel.refresh(vec![(1, card("original", true))]);
        panel.toggle(1);
        panel.refresh(vec![(1, card("new", true))]);
        assert_eq!(panel.selected, None);
        panel.toggle(1);
        panel.refresh(vec![(2, card("other", true))]);
        assert_eq!(panel.selected, None);
        panel.toggle(1);
        assert_eq!(panel.selected, None);
    }
}
