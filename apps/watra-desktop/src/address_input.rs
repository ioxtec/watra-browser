/// Turn address-bar input into a web destination without accepting local or script URLs.
pub(crate) fn navigation_target(input: &str) -> Option<url::Url> {
    let value = input.trim();
    if value.is_empty() {
        return None;
    }
    if let Ok(parsed) = url::Url::parse(value) {
        if matches!(parsed.scheme(), "http" | "https") {
            return Some(parsed);
        }
        // A dotted scheme can be a host with a port, such as example.com:8080.
        if !parsed.scheme().contains('.') && parsed.scheme() != "localhost" {
            return search_target(value);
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
        return Some(parsed);
    }
    search_target(value)
}

fn search_target(value: &str) -> Option<url::Url> {
    let mut target = url::Url::parse("https://www.google.com/search").ok()?;
    target.query_pairs_mut().append_pair("q", value);
    Some(target)
}

#[cfg(test)]
mod tests {
    use super::navigation_target;

    #[test]
    fn normalizes_host_and_accepts_explicit_web_schemes() {
        assert_eq!(
            navigation_target(" wikipedia.org ").unwrap().as_str(),
            "https://wikipedia.org/"
        );
        assert_eq!(
            navigation_target("HTTP://example.com/path")
                .unwrap()
                .as_str(),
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
            let target = navigation_target(input).unwrap();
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
            navigation_target("example.com:8080/path").unwrap().as_str(),
            "https://example.com:8080/path"
        );
        assert_eq!(
            navigation_target("LOCALHOST:3000").unwrap().as_str(),
            "https://localhost:3000/"
        );
        assert_eq!(
            navigation_target("[::1]:3000").unwrap().as_str(),
            "https://[::1]:3000/"
        );
    }

    #[test]
    fn ignores_empty_input() {
        assert!(navigation_target("  ").is_none());
    }
}
