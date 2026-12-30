use std::collections::{BTreeMap, BTreeSet, VecDeque};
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

const MAX_SITES: usize = 64;
type Counts = BTreeMap<&'static str, u64>;

#[derive(Default)]
pub(crate) struct BlockedRequests(VecDeque<(String, Counts)>);

impl BlockedRequests {
    pub(crate) fn record(&mut self, site: &str, destination: &'static str) {
        let mut entry = self
            .0
            .iter()
            .position(|(key, _)| key == site)
            .and_then(|index| self.0.remove(index))
            .unwrap_or_else(|| (site.to_owned(), Counts::new()));
        let count = entry.1.entry(destination).or_default();
        *count = count.saturating_add(1);
        self.0.push_front(entry);
        self.0.truncate(MAX_SITES);
    }

    pub(crate) fn counts(&self, site: &str) -> Vec<(&'static str, u64)> {
        self.0
            .iter()
            .find(|(key, _)| key == site)
            .map(|(_, counts)| {
                let mut rows: Vec<_> = counts.iter().map(|(&host, &count)| (host, count)).collect();
                // Stable sorting preserves alphabetical order for equal counts.
                rows.sort_by_key(|&(_, count)| std::cmp::Reverse(count));
                rows
            })
            .unwrap_or_default()
    }

    pub(crate) fn reset(&mut self, site: &str) {
        self.0.retain(|(key, _)| key != site);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_are_scoped_to_the_site_and_space() {
        let mut first = BlockedRequests::default();
        let other = BlockedRequests::default();
        first.record("a.test", AD_HOSTS[0]);
        first.record("b.test", AD_HOSTS[1]);
        first.record("a.test", AD_HOSTS[0]);
        assert_eq!(first.counts("a.test"), [(AD_HOSTS[0], 2)]);
        assert!(other.counts("a.test").is_empty());
        first.reset("a.test");
        assert!(first.counts("a.test").is_empty());
        assert_eq!(first.counts("b.test"), [(AD_HOSTS[1], 1)]);
    }

    #[test]
    fn most_frequent_destinations_come_first_with_alphabetical_ties() {
        let mut stats = BlockedRequests::default();
        for index in [1, 2, 0, 2] {
            stats.record("site.test", AD_HOSTS[index]);
        }
        assert_eq!(
            stats.counts("site.test"),
            [(AD_HOSTS[2], 2), (AD_HOSTS[0], 1), (AD_HOSTS[1], 1)]
        );
    }

    #[test]
    fn evicts_the_least_recently_blocked_site() {
        let mut stats = BlockedRequests::default();
        for i in 0..MAX_SITES {
            stats.record(&format!("{i}.test"), AD_HOSTS[0]);
        }
        stats.record("0.test", AD_HOSTS[1]);
        stats.record("new.test", AD_HOSTS[2]);
        assert_eq!(stats.counts("0.test").len(), 2);
        assert!(stats.counts("1.test").is_empty());
    }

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
