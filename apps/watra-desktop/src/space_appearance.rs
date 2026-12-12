use gpui::SharedString;
use serde::{Deserialize, Deserializer, Serialize};
use unicode_width::UnicodeWidthChar;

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

    pub(crate) fn light_background(self) -> u32 {
        match self {
            Self::Slate => 0xf0edf0,
            Self::Rose => 0xf6e8ed,
            Self::Lavender => 0xeeeaf8,
            Self::Ocean => 0xe7eff6,
            Self::Forest => 0xe6f1e9,
            Self::Amber => 0xf5ebdc,
            Self::Charcoal => 0xe9ebf0,
            Self::Clay => 0xf6e9e3,
        }
    }

    pub(crate) fn css_background(self) -> String {
        format!("#{:06x}", self.background())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub(crate) struct AccentColor(u32);

impl AccentColor {
    pub(crate) fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let hex = text.strip_prefix('#').unwrap_or(text);
        if hex.len() != 6 || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return None;
        }
        u32::from_str_radix(hex, 16).ok().map(Self)
    }

    fn rgb(self) -> u32 {
        self.0 & 0xFF_FFFF
    }
}

fn luminance(color: u32) -> f64 {
    let channel = |shift: u32| {
        let value = f64::from((color >> shift) & 255) / 255.0;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
}

fn contrast_ratio(foreground: f64, background: f64) -> f64 {
    (foreground.max(background) + 0.05) / (foreground.min(background) + 0.05)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub(crate) struct CustomSpaceIcon(char);

impl CustomSpaceIcon {
    pub(crate) fn parse(text: &str) -> Option<Self> {
        let mut characters = text.trim().chars();
        let symbol = characters.next()?;
        if characters.next().is_some() || !matches!(symbol.width(), Some(1 | 2)) {
            return None;
        }
        Some(Self(symbol))
    }
}

fn deserialize_custom_icon<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<CustomSpaceIcon>, D::Error> {
    Ok(Option::<String>::deserialize(deserializer)?
        .as_deref()
        .and_then(CustomSpaceIcon::parse))
}

/// Appearance is stored with each space and defaults safely for old snapshots.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SpaceAppearance {
    pub(crate) icon: SpaceIcon,
    #[serde(
        default,
        deserialize_with = "deserialize_custom_icon",
        skip_serializing_if = "Option::is_none"
    )]
    pub(crate) custom_icon: Option<CustomSpaceIcon>,
    pub(crate) theme: SpaceTheme,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) custom_accent: Option<AccentColor>,
}

impl SpaceAppearance {
    pub(crate) fn icon_glyph(self) -> SharedString {
        self.custom_icon.map_or_else(
            || self.icon.glyph().into(),
            |icon| icon.0.to_string().into(),
        )
    }

    pub(crate) fn accent(self) -> u32 {
        self.custom_accent
            .map_or(self.theme.accent(), AccentColor::rgb)
    }

    pub(crate) fn accent_text(self) -> u32 {
        self.accent_text_on(self.theme.background())
    }

    pub(crate) fn accent_text_on(self, background: u32) -> u32 {
        let background = luminance(background);
        let color = self.accent();
        if contrast_ratio(luminance(color), background) >= 4.5 {
            return color;
        }

        let preset = self.theme.accent();
        if contrast_ratio(luminance(preset), background) >= 4.5 {
            return preset;
        }

        if contrast_ratio(0., background) >= contrast_ratio(1., background) {
            0x000000
        } else {
            0xffffff
        }
    }

    pub(crate) fn accent_hex(self) -> String {
        format!("#{:06X}", self.accent())
    }

    pub(crate) fn for_new_space(index: usize) -> Self {
        Self {
            icon: SpaceIcon::ALL[index % SpaceIcon::ALL.len()],
            custom_icon: None,
            theme: SpaceTheme::ALL[index % SpaceTheme::ALL.len()],
            custom_accent: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accent_text_preserves_readable_custom_colors_on_light_surfaces() {
        let appearance = SpaceAppearance {
            custom_accent: AccentColor::parse("#174F92"),
            ..SpaceAppearance::default()
        };
        assert_eq!(appearance.accent_text_on(0xf6f2ee), 0x174f92);
    }

    #[test]
    fn accent_text_falls_back_to_readable_text_when_the_selected_accent_blends_in() {
        for theme in SpaceTheme::ALL {
            for background in [0xf6f2ee, 0x777777, theme.background()] {
                let appearance = SpaceAppearance {
                    theme,
                    custom_accent: Some(AccentColor(background)),
                    ..SpaceAppearance::default()
                };
                let ratio = contrast_ratio(
                    luminance(appearance.accent_text_on(background)),
                    luminance(background),
                );
                assert!(ratio >= 4.5, "{theme:?} on #{background:06x}: {ratio}");
            }
        }
    }

    #[test]
    fn custom_icons_accept_one_visible_symbol() {
        for symbol in ["🧭", "星", "  ✦  "] {
            assert!(CustomSpaceIcon::parse(symbol).is_some());
        }
        for invalid in ["", "  ", "AB", "\n", "\u{301}", "\u{200d}", "\u{202e}"] {
            assert_eq!(CustomSpaceIcon::parse(invalid), None);
        }
    }

    #[test]
    fn custom_icons_round_trip_with_a_preset_fallback() {
        let mut appearance = SpaceAppearance {
            icon: SpaceIcon::Book,
            custom_icon: CustomSpaceIcon::parse("🧭"),
            ..Default::default()
        };
        let mut snapshot = serde_json::to_value(appearance).unwrap();
        assert_eq!(
            serde_json::from_value::<SpaceAppearance>(snapshot.clone()).unwrap(),
            appearance
        );
        assert_eq!(appearance.icon_glyph().as_ref(), "🧭");
        appearance.custom_icon = None;
        snapshot["custom_icon"] = serde_json::json!("two words");
        assert_eq!(
            serde_json::from_value::<SpaceAppearance>(snapshot).unwrap(),
            appearance
        );
        assert_eq!(appearance.icon_glyph().as_ref(), SpaceIcon::Book.glyph());
    }

    #[test]
    fn legacy_appearance_keeps_its_preset_and_custom_accent_round_trips() {
        let legacy: SpaceAppearance =
            serde_json::from_str(r#"{"icon":"home","theme":"ocean"}"#).unwrap();
        assert_eq!(legacy.accent(), SpaceTheme::Ocean.accent());
        assert_eq!(legacy.custom_accent, None);

        let custom = SpaceAppearance {
            custom_accent: AccentColor::parse("  #a8D8ff "),
            ..legacy
        };
        let restored: SpaceAppearance =
            serde_json::from_value(serde_json::to_value(custom).unwrap()).unwrap();
        assert_eq!(restored.accent_hex(), "#A8D8FF");
        assert_eq!(restored.theme.background(), legacy.theme.background());
        assert_eq!(restored.accent_text(), 0xA8_D8_FF);
    }

    #[test]
    fn invalid_hex_is_rejected_and_dark_accents_preserve_foreground_legibility() {
        for value in ["", "#123", "#12345678", "gg1122", "0x123456"] {
            assert_eq!(AccentColor::parse(value), None);
        }
        let appearance = SpaceAppearance {
            custom_accent: AccentColor::parse("000000"),
            ..SpaceAppearance::default()
        };
        assert_eq!(appearance.accent_hex(), "#000000");
        assert_eq!(appearance.accent_text(), SpaceTheme::Slate.accent());
    }
}
