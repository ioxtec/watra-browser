use serde::Deserialize;
use std::sync::Arc;

pub(crate) struct MediaCard {
    pub(crate) context: String,
    pub(crate) playback: MediaPlayback,
    pub(crate) title: Option<String>,
    pub(crate) artist: Option<String>,
    pub(crate) artwork: Option<Arc<gpui::RenderImage>>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
pub(crate) struct MediaPlayback {
    pub(crate) player: u32,
    pub(crate) playing: bool,
    pub(crate) elapsed: u64,
    pub(crate) duration: Option<u64>,
    pub(crate) volume: u8,
}

#[derive(Clone, Copy)]
pub(crate) enum MediaAction {
    PlayPause,
    Seek(u64),
    VolumeStep(i8),
}
