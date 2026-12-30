use gpui::WindowAppearance;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ColorScheme {
    System,
    Light,
    #[default]
    Dark,
}

impl ColorScheme {
    pub(crate) const ALL: [Self; 3] = [Self::System, Self::Light, Self::Dark];

    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::System => "settings-color-scheme-system",
            Self::Light => "settings-color-scheme-light",
            Self::Dark => "settings-color-scheme-dark",
        }
    }

    pub(crate) fn tone(self, appearance: WindowAppearance) -> ChromeTone {
        match self {
            Self::Light => ChromeTone::Light,
            Self::Dark => ChromeTone::Dark,
            Self::System => match appearance {
                WindowAppearance::Light | WindowAppearance::VibrantLight => ChromeTone::Light,
                WindowAppearance::Dark | WindowAppearance::VibrantDark => ChromeTone::Dark,
            },
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum ChromeTone {
    Light,
    #[default]
    Dark,
}

#[derive(Clone, Copy)]
pub(crate) struct ChromePalette {
    pub(crate) text: u32,
    pub(crate) muted: u32,
    pub(crate) dim: u32,
    pub(crate) overlay: u32,
    pub(crate) line: u32,
    pub(crate) hover: u32,
    pub(crate) pressed: u32,
    pub(crate) background: u32,
    pub(crate) sidebar: u32,
    pub(crate) panel: u32,
    pub(crate) border: u32,
    pub(crate) control: u32,
    pub(crate) control_hover: u32,
    pub(crate) selected: u32,
    pub(crate) warning: u32,
}

impl ChromePalette {
    pub(crate) fn for_page(background: u32) -> Self {
        use crate::space_appearance::contrast_ratio;
        let (tone, ink) = if contrast_ratio(0, background) >= contrast_ratio(0xffffff, background) {
            (ChromeTone::Light, 0)
        } else {
            (ChromeTone::Dark, 0xffffff)
        };
        let mut palette = tone.palette();
        palette.background = background;
        for color in [
            &mut palette.text,
            &mut palette.muted,
            &mut palette.dim,
            &mut palette.warning,
        ] {
            if contrast_ratio(*color, background) < 4.5 {
                *color = ink;
            }
        }
        palette
    }
}

#[test]
fn toolbar_ink_contrasts_with_page_headers() {
    for bg in [0x000000, 0xf5f5f7, 0x787878, 0x18436a, 0xffcb00, 0xd02261] {
        let palette = ChromePalette::for_page(bg);
        for ink in [palette.text, palette.muted, palette.dim, palette.warning] {
            assert!(crate::space_appearance::contrast_ratio(ink, bg) >= 4.5);
        }
    }
}

impl ChromeTone {
    pub(crate) fn palette(self) -> ChromePalette {
        match self {
            Self::Light => ChromePalette {
                text: 0x252327,
                muted: 0x514b54,
                dim: 0x625a65,
                overlay: 0x302a34,
                line: 0x302a3433,
                hover: 0x302a3410,
                pressed: 0x302a3420,
                background: 0xf7f6f7,
                sidebar: 0xeeecef,
                panel: 0xfdfcfd,
                border: 0xd4cfd6,
                control: 0xebe8ed,
                control_hover: 0xe0dce5,
                selected: 0xdcd5e4,
                warning: 0x8c3328,
            },
            Self::Dark => ChromePalette {
                text: 0xf3eee6,
                muted: 0xc3b9ab,
                dim: crate::space_appearance::DARK_CHROME_DIM,
                overlay: 0xffffff,
                line: 0xffffff12,
                hover: 0xffffff10,
                pressed: 0xffffff20,
                background: 0x1b1916,
                sidebar: 0x242629,
                panel: 0x302a23,
                border: 0x433a30,
                control: 0x30353d,
                control_hover: 0x383d45,
                selected: 0x49515b,
                warning: 0xffb7a9,
            },
        }
    }
}

impl Default for ChromePalette {
    fn default() -> Self {
        ChromeTone::default().palette()
    }
}
