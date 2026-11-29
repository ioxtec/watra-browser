use fluent_bundle::{FluentBundle, FluentResource};
use std::str::FromStr;
use unic_langid::LanguageIdentifier;

const ENGLISH: &str = include_str!("../locales/en-US.ftl");
const POLISH: &str = include_str!("../locales/pl-PL.ftl");

/// Holds the selected Fluent catalog for the lifetime of the desktop UI.
pub(crate) struct Localization {
    locale: LanguageIdentifier,
    bundle: FluentBundle<FluentResource>,
}

impl Localization {
    /// Selects the first supported system locale, then falls back to English.
    pub(crate) fn from_system() -> Self {
        let locale = sys_locale::get_locales()
            .filter_map(|value| normalize_locale(&value))
            .find(|locale| matches!(locale.language.as_str(), "en" | "pl"))
            .unwrap_or_else(|| LanguageIdentifier::from_str("en-US").expect("valid locale"));

        Self::for_locale(locale)
    }

    pub(crate) fn for_locale(locale: LanguageIdentifier) -> Self {
        let source = match locale.language.as_str() {
            "pl" => POLISH,
            _ => ENGLISH,
        };
        let resource = FluentResource::try_new(source.to_owned())
            .expect("localization resources must be valid Fluent files");
        let mut bundle = FluentBundle::new(vec![locale.clone()]);
        bundle
            .add_resource(resource)
            .expect("localization resources must not define duplicate messages");

        Self { locale, bundle }
    }

    /// Formats a message, returning its identifier if the catalog has no entry.
    pub(crate) fn text(&self, id: &str) -> String {
        let Some(message) = self.bundle.get_message(id) else {
            return id.to_owned();
        };
        let Some(pattern) = message.value() else {
            return id.to_owned();
        };

        let mut errors = Vec::new();
        self.bundle
            .format_pattern(pattern, None, &mut errors)
            .into_owned()
    }

    pub(crate) fn locale(&self) -> &LanguageIdentifier {
        &self.locale
    }
}

fn normalize_locale(value: &str) -> Option<LanguageIdentifier> {
    let value = value
        .split(['.', '@'])
        .next()
        .unwrap_or_default()
        .replace('_', "-");
    LanguageIdentifier::from_str(&value).ok()
}

#[cfg(test)]
mod tests {
    use super::{Localization, normalize_locale};
    use std::str::FromStr;
    use unic_langid::LanguageIdentifier;

    #[test]
    fn normalizes_system_locale_variants() {
        assert_eq!(
            normalize_locale("pl_PL.UTF-8"),
            Some(LanguageIdentifier::from_str("pl-PL").unwrap())
        );
    }

    #[test]
    fn formats_messages_from_the_selected_catalog() {
        let polish = Localization::for_locale(LanguageIdentifier::from_str("pl-PL").unwrap());
        let english = Localization::for_locale(LanguageIdentifier::from_str("en-US").unwrap());

        assert_eq!(polish.text("new-tab"), "Nowa karta");
        assert_eq!(english.text("new-tab"), "New Tab");
    }
}
