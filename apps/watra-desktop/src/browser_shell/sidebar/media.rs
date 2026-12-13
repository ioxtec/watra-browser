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

pub(super) fn render(shell: &BrowserShell, cx: &mut Context<BrowserShell>) -> Vec<Stateful<Div>> {
    shell
        .renderer
        .media_cards(&shell.space_id)
        .into_iter()
        .filter_map(|(id, card)| {
            let tab = shell.tabs.iter().find(|tab| tab.id == id)?;
            Some(render_card(shell, tab, card, cx))
        })
        .collect()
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
    }: MediaCard,
    cx: &mut Context<BrowserShell>,
) -> Stateful<Div> {
    let palette = shell.chrome();
    let player = Player {
        tab: tab.id,
        document: context,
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
                .when_some(artwork, |header, artwork| {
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
                                .child(title.unwrap_or_else(|| tab.title.clone())),
                        )
                        .when_some(artist, |labels, artist| {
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
                .when(playback.playing, |header| {
                    header.child(playback_indicator(shell))
                }),
        )
        .child(progress(shell, playback, &player, cx))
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

fn playback_indicator(shell: &BrowserShell) -> AnyElement {
    let palette = shell.chrome();
    let label = shell.localization.text("media-playing");
    let accent = rgb(shell.chrome_accent());
    let indicator = div()
        .id("media-playing")
        .flex()
        .flex_none()
        .items_end()
        .gap(px(2.))
        .h(px(10.))
        .tooltip(move |_, cx| cx.new(|_| Tooltip(label.clone(), palette)).into());
    let draw = move |indicator: Stateful<Div>, phase: f32| {
        indicator.children([0., 0.26, 0.62].map(|offset| {
            let height = 6. + ((phase + offset) * TAU).sin() * 3.;
            div().w(px(2.)).h(px(height)).rounded(px(1.)).bg(accent)
        }))
    };
    if shell.reduce_motion {
        return draw(indicator, 0.).into_any_element();
    }
    indicator
        .with_animation(
            "media-playing-motion",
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
