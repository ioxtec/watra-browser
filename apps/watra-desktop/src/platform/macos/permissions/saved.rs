use crate::renderer_host::{PermissionKind, SitePermission};
use cef::{
    CefString, CefStringList, ContentSettingTypes as Kind, ContentSettingValues as Setting,
    ImplDictionaryValue, ImplPreferenceManager, ImplRequestContext, ImplValue, RequestContext,
};

// Chromium stores origin-specific decisions as "primary,secondary" patterns.
// Never convert a wildcard primary or an embedded-site exception to a URL.
fn exact_site(pattern: &str) -> Option<String> {
    let (primary, secondary) = pattern.split_once(',')?;
    let site = super::origin(primary)?;
    (site == primary && (secondary == "*" || secondary == primary)).then_some(site)
}

pub(in super::super) fn list(context: &RequestContext) -> Option<Vec<SitePermission>> {
    let mut rows = Vec::new();
    for (name, kind) in [
        ("geolocation", PermissionKind::Location),
        ("notifications", PermissionKind::Notifications),
    ] {
        let key = format!("profile.content_settings.exceptions.{name}");
        let entries = context
            .preference(Some(&CefString::from(key.as_str())))?
            .dictionary()?;
        let mut keys = CefStringList::default();
        if entries.keys(Some(&mut keys)) == 0 {
            return None;
        }
        for key in keys {
            let Some(origin) = exact_site(&key) else {
                continue;
            };
            let Some(entry) = entries.dictionary(Some(&CefString::from(key.as_str()))) else {
                continue;
            };
            let value = entry.int(Some(&CefString::from("setting"))) as u32;
            if value == Setting::ALLOW.get_raw() || value == Setting::BLOCK.get_raw() {
                rows.push(SitePermission {
                    origin,
                    kind,
                    allowed: value == Setting::ALLOW.get_raw(),
                });
            }
        }
    }
    rows.sort();
    Some(rows)
}

pub(in super::super) fn reset(context: &RequestContext, row: &SitePermission) -> bool {
    if !list(context).is_some_and(|rows| rows.contains(row)) {
        return false;
    }
    let kind = match row.kind {
        PermissionKind::Location => Kind::GEOLOCATION,
        PermissionKind::Notifications => Kind::NOTIFICATIONS,
    };
    let url = CefString::from(row.origin.as_str());
    context.set_content_setting(Some(&url), Some(&url), kind, Setting::DEFAULT);
    list(context).is_some_and(|rows| {
        !rows
            .iter()
            .any(|r| r.origin == row.origin && r.kind == row.kind)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_exact_first_party_settings_are_resettable() {
        assert_eq!(
            exact_site("https://site.test:8443,*").as_deref(),
            Some("https://site.test:8443")
        );
        for pattern in [
            "*,*",
            "https://[*.]site.test,*",
            "https://site.test,https://other.test",
            "https://site.test/path,*",
            "https://user@site.test,*",
            "file:///,*",
        ] {
            assert_eq!(exact_site(pattern), None);
        }
    }
}
