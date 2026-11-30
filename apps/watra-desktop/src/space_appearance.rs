use serde::{Deserialize, Serialize};

/// Built-in icons keep saved spaces independent of installed icon fonts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SpaceIcon {
    #[default]
    Fire,
    Home,
    Work,
    Book,
    Art,
    Music,
    Leaf,
    Moon,
}

impl SpaceIcon {
    pub(crate) const ALL: [Self; 8] = [
        Self::Fire,
        Self::Home,
        Self::Work,
        Self::Book,
        Self::Art,
        Self::Music,
        Self::Leaf,
        Self::Moon,
    ];

    pub(crate) fn glyph(self) -> &'static str {
        match self {
            Self::Fire => "🔥",
            Self::Home => "⌂",
            Self::Work => "▣",
            Self::Book => "▤",
            Self::Art => "✦",
            Self::Music => "♫",
            Self::Leaf => "❀",
            Self::Moon => "☾",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SpaceTheme {
    #[default]
    Slate,
    Rose,
    Lavender,
    Ocean,
    Forest,
    Amber,
    Charcoal,
    Clay,
}

impl SpaceTheme {
    pub(crate) const ALL: [Self; 8] = [
        Self::Slate,
        Self::Rose,
        Self::Lavender,
        Self::Ocean,
        Self::Forest,
        Self::Amber,
        Self::Charcoal,
        Self::Clay,
    ];

    pub(crate) fn background(self) -> u32 {
        match self {
            Self::Slate => 0x262329,
            Self::Rose => 0x30242c,
            Self::Lavender => 0x29263a,
            Self::Ocean => 0x202c38,
            Self::Forest => 0x213129,
            Self::Amber => 0x352c22,
            Self::Charcoal => 0x1d1e24,
            Self::Clay => 0x382a29,
        }
    }

    pub(crate) fn accent(self) -> u32 {
        match self {
            Self::Slate => 0xe7a957,
            Self::Rose => 0xe4a3b4,
            Self::Lavender => 0xbdb0ef,
            Self::Ocean => 0x89b9df,
            Self::Forest => 0x93cba8,
            Self::Amber => 0xe9bd76,
            Self::Charcoal => 0xd0d3dd,
            Self::Clay => 0xdcb5a4,
        }
    }

    pub(crate) fn css_background(self) -> String {
        format!("#{:06x}", self.background())
    }
}

/// Appearance is stored with each space and defaults safely for old snapshots.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SpaceAppearance {
    pub(crate) icon: SpaceIcon,
    pub(crate) theme: SpaceTheme,
}

impl SpaceAppearance {
    pub(crate) fn for_new_space(index: usize) -> Self {
        Self {
            icon: SpaceIcon::ALL[index % SpaceIcon::ALL.len()],
            theme: SpaceTheme::ALL[index % SpaceTheme::ALL.len()],
        }
    }
}
