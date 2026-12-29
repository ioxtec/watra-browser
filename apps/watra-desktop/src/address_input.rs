#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SearchEngine {
    #[default]
    Google,
    DuckDuckGo,
    Bing,
}

impl SearchEngine {
    pub(crate) const ALL: [Self; 3] = [Self::Google, Self::DuckDuckGo, Self::Bing];

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Google => "Google",
            Self::DuckDuckGo => "DuckDuckGo",
            Self::Bing => "Bing",
        }
    }

    fn endpoint(self) -> &'static str {
        match self {
            Self::Google => "https://www.google.com/search",
            Self::DuckDuckGo => "https://duckduckgo.com/",
            Self::Bing => "https://www.bing.com/search",
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Destination {
    Location(url::Url),
    Search(url::Url),
}

impl Destination {
    pub(crate) fn into_url(self) -> url::Url {
        match self {
            Self::Location(url) | Self::Search(url) => url,
        }
    }
}

pub(crate) fn web_url_without_user_info(address: &str) -> Option<url::Url> {
    let mut url = url::Url::parse(address).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    if !url.username().is_empty() || url.password().is_some() {
        url.set_password(None).ok()?;
        url.set_username("").ok()?;
    }
    Some(url)
}

/// Turn address-bar input into a web destination without accepting local or script URLs.
pub(crate) fn navigation_target(input: &str, engine: SearchEngine) -> Option<Destination> {
    let value = input.trim();
    if value.is_empty() {
        return None;
    }
    if let Ok(parsed) = url::Url::parse(value) {
        if matches!(parsed.scheme(), "http" | "https") {
            return Some(Destination::Location(parsed));
        }
        // A dotted scheme can be a host with a port, such as example.com:8080.
        if !parsed.scheme().contains('.') && parsed.scheme() != "localhost" {
            return search_target(value, engine);
        }
    }
    if !value.contains('@')
        && !value.contains("://")
        && !value.contains(char::is_whitespace)
        && (value.contains('.')
            || value
                .get(.."localhost".len())
                .is_some_and(|host| host.eq_ignore_ascii_case("localhost"))
            || value.starts_with('['))
        && let Ok(parsed) = url::Url::parse(&format!("https://{value}"))
        && parsed.host_str().is_some()
    {
        return Some(Destination::Location(parsed));
    }
    search_target(value, engine)
}

fn search_target(value: &str, engine: SearchEngine) -> Option<Destination> {
    let mut target = url::Url::parse(engine.endpoint()).ok()?;
    target.query_pairs_mut().append_pair("q", value);
    Some(Destination::Search(target))
}

#[cfg(test)]
mod tests {
    use super::{Destination, SearchEngine};

    fn navigation_target(input: &str) -> Option<Destination> {
        super::navigation_target(input, SearchEngine::default())
    }

    #[test]
    fn providers_encode_one_query_and_leave_web_addresses_alone() {
        for engine in SearchEngine::ALL {
            let query = "Łódź & Rust #1 + ?q=two";
            let Some(Destination::Search(target)) = super::navigation_target(query, engine) else {
                panic!()
            };
            assert_eq!(target.as_str().split('?').next(), Some(engine.endpoint()));
            assert_eq!(
                target.query_pairs().collect::<Vec<_>>(),
                vec![("q".into(), query.into())]
            );
            assert_eq!(
                super::navigation_target("example.org", engine),
                navigation_target("example.org")
            );
        }
    }

    fn url(input: &str) -> url::Url {
        navigation_target(input).unwrap().into_url()
    }

    #[test]
    fn identifies_the_action_shown_to_the_user() {
        assert!(matches!(
            navigation_target("wikipedia.org"),
            Some(Destination::Location(_))
        ));
        assert!(matches!(
            navigation_target("rust browser"),
            Some(Destination::Search(_))
        ));
        assert!(matches!(
            navigation_target("https://www.google.com/search?q=rust"),
            Some(Destination::Location(_))
        ));
    }

    #[test]
    fn normalizes_host_and_accepts_explicit_web_schemes() {
        assert_eq!(url(" wikipedia.org ").as_str(), "https://wikipedia.org/");
        assert_eq!(
            url("HTTP://example.com/path").as_str(),
            "http://example.com/path"
        );
    }

    #[test]
    fn encodes_search_query_without_executing_script_url() {
        for input in [
            "rust & cef",
            "javascript:alert(1)",
            "mailto:foo@example.com",
            "file:///private/example.txt",
        ] {
            let target = url(input);
            assert_eq!(target.host_str(), Some("www.google.com"));
            assert_eq!(
                target.query_pairs().find(|(key, _)| key == "q").unwrap().1,
                input
            );
        }
    }

    #[test]
    fn host_with_port_remains_a_web_destination() {
        assert_eq!(
            url("example.com:8080/path").as_str(),
            "https://example.com:8080/path"
        );
        assert_eq!(url("LOCALHOST:3000").as_str(), "https://localhost:3000/");
        assert_eq!(url("[::1]:3000").as_str(), "https://[::1]:3000/");
    }

    #[test]
    fn ignores_empty_input() {
        assert!(navigation_target("  ").is_none());
    }
}
