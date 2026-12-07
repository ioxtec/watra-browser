use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct PageDarkening {
    pub(crate) enabled: bool,
    pub(crate) exceptions: BTreeSet<String>,
}

impl PageDarkening {
    pub(crate) fn applies_to(&self, url: &str) -> bool {
        self.enabled && hostname(url).is_some_and(|host| !self.exceptions.contains(&host))
    }
}

pub(crate) fn hostname(url: &str) -> Option<String> {
    let url = url::Url::parse(url).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    let host = url.host_str()?.trim_end_matches('.');
    (!host.is_empty()).then(|| host.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exceptions_match_only_the_normalized_hostname() {
        let settings = PageDarkening {
            enabled: true,
            exceptions: ["example.test".into()].into(),
        };
        assert!(!settings.applies_to("http://user:password@EXAMPLE.TEST.:8080/page"));
        assert!(!settings.applies_to("https://example.test/other"));
        assert!(settings.applies_to("https://www.example.test/"));
        assert!(settings.applies_to("https://example.test.other.local/"));
        assert!(!settings.applies_to("data:text/html,Hello"));
        assert!(!PageDarkening::default().applies_to("https://example.test/"));
    }
}
