use std::collections::BTreeSet;
use url::Url;

pub(crate) type SiteExceptions = BTreeSet<String>;

// Google Publisher Ads Audits documents these dedicated serving endpoints:
// https://developers.google.com/publisher-ads-audits/reference/audits/ad-request-from-page-start
// https://developers.google.com/publisher-ads-audits/reference/audits/loads-ad-tag-over-https
pub(crate) const AD_HOSTS: &[&str] = &[
    "googleads.g.doubleclick.net",
    "pagead2.googlesyndication.com",
    "securepubads.g.doubleclick.net",
];

pub(crate) fn web_host(url: &Url) -> Option<&str> {
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    let host = url.host_str()?.trim_end_matches('.');
    (!host.is_empty()).then_some(host)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn site_keys_use_the_canonical_host_without_scheme_or_port() {
        for address in [
            "https://EXAMPLE.test.:1234/some/path",
            "http://example.test/other",
        ] {
            assert_eq!(
                web_host(&Url::parse(address).unwrap()),
                Some("example.test")
            );
        }
        assert_eq!(
            web_host(&Url::parse("https://bücher.example/").unwrap()),
            Some("xn--bcher-kva.example")
        );
        assert_eq!(
            web_host(&Url::parse("file://example.test/a").unwrap()),
            None
        );
    }
}
