use crate::localization::Localization;

const URL_PREFIX: &str = "data:text/html;charset=utf-8;watra-new-tab=1,";

const HTML: &str = r##"<!doctype html>
<html>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width">
<title>{{new-tab}}</title>
<style>
* { box-sizing: border-box }
body {
  margin: 0; min-height: 100vh; display: grid; place-items: center;
  --surface: var(--watra-background, {{theme-background}});
  background: var(--surface);
  background: linear-gradient(var(--surface), transparent 22%), radial-gradient(ellipse at 50% 32%, var(--surface), color-mix(in srgb, var(--surface) 66%, #120f0c));
  color: #f3eee6;
  font: 15px -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif;
}
.home { margin-top: -8vh; text-align: center }
.fire { position: relative; width: 100px; height: 100px; margin: 0 auto 22px }
.glow {
  position: absolute; inset: 8px; border-radius: 50%;
  background: radial-gradient(circle, #e5a95466, transparent 70%); filter: blur(8px);
}
.fire svg { position: absolute; inset: 7px; width: 86px; height: 86px; overflow: visible }
h1 { margin: 0 0 8px; font-size: 23px; font-weight: 500 }
p { max-width: 500px; padding: 0 20px; line-height: 1.5; margin: 0 auto 28px; color: #c3b9ab }
.links { display: flex; justify-content: center; gap: 8px; flex-wrap: wrap; padding: 0 16px }
.links a {
  min-width: 96px; padding: 12px 14px; border: 1px solid #ffffff15;
  border-radius: 11px; background: #ffffff08; color: #f1eded;
  text-decoration: none; transition: background .15s, border-color .15s;
}
.links a:hover { background: #ffffff14; border-color: #ffffff28 }
@media (prefers-reduced-motion: reduce) { .links a { transition: none } }
.symbol { display: block; margin-bottom: 7px; font-size: 19px }
</style>
<body>
  <main class="home">
    <div class="fire" aria-hidden="true">
      <div class="glow"></div>
      <!-- Crossed logs and a layered flame make the mark read as a small campfire. -->
      <svg viewBox="0 0 100 100" fill="none" xmlns="http://www.w3.org/2000/svg">
        <defs>
          <linearGradient id="flame" x1="29" y1="16" x2="69" y2="80" gradientUnits="userSpaceOnUse">
            <stop stop-color="#FFD27C"/><stop offset=".58" stop-color="#F1874D"/><stop offset="1" stop-color="#C84F3B"/>
          </linearGradient>
          <linearGradient id="core" x1="38" y1="53" x2="58" y2="81" gradientUnits="userSpaceOnUse">
            <stop stop-color="#FFF0B2"/><stop offset="1" stop-color="#F2AA55"/>
          </linearGradient>
          <linearGradient id="wood" x1="22" y1="80" x2="77" y2="92" gradientUnits="userSpaceOnUse">
            <stop stop-color="#9B5438"/><stop offset=".5" stop-color="#D58A48"/><stop offset="1" stop-color="#754331"/>
          </linearGradient>
        </defs>
        <path d="M23 79L74 88" stroke="url(#wood)" stroke-width="9" stroke-linecap="round"/>
        <path d="M31 91L69 76" stroke="url(#wood)" stroke-width="9" stroke-linecap="round"/>
        <path d="M50 10C54 24 68 29 70 43C82 54 77 72 65 81C57 88 45 89 35 84C20 77 16 62 23 49C27 41 34 35 35 25C41 31 42 38 40 44C48 38 52 26 50 10Z" fill="url(#flame)"/>
        <path d="M53 50C58 57 64 63 61 71C58 81 45 84 38 77C31 71 34 62 41 57C45 54 50 53 53 50Z" fill="url(#core)"/>
      </svg>
    </div>
    <h1>{{heading}}</h1>
    <p>{{new-tab-subtitle}}</p>
    <nav class="links" aria-label="{{shortcuts-label}}">
      <a href="https://www.google.com"><span class="symbol">⌕</span>Google</a>
      <a href="https://www.youtube.com"><span class="symbol">▶</span>YouTube</a>
      <a href="https://www.wikipedia.org"><span class="symbol">◈</span>Wikipedia</a>
    </nav>
  </main>
</body>
</html>"##;

pub(super) fn url(localization: &Localization, background: u32, private: bool) -> String {
    // Keep the generated page self-contained while sourcing visible copy from Fluent.
    let heading = if private {
        localization.text("private-space")
    } else {
        "Watra".to_owned()
    };
    let html = HTML
        .replace("{{heading}}", &escape_html(&heading))
        .replace("{{theme-background}}", &format!("#{background:06x}"))
        .replace("{{new-tab}}", &escape_html(&localization.text("new-tab")))
        .replace(
            "{{new-tab-subtitle}}",
            &escape_html(&localization.text(if private {
                "private-detail"
            } else {
                "new-tab-subtitle"
            })),
        )
        .replace(
            "{{shortcuts-label}}",
            &escape_html(&localization.text("shortcuts-label")),
        );
    let mut url = String::from(URL_PREFIX);
    for byte in html.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
            url.push(byte as char);
        } else {
            use std::fmt::Write as _;
            let _ = write!(url, "%{byte:02X}");
        }
    }
    url
}

pub(crate) fn is_new_tab_url(url: &str) -> bool {
    url.starts_with(URL_PREFIX)
}

pub(crate) fn background_update_script(background: u32) -> String {
    let background = format!("#{background:06x}");
    // The frame can navigate before CEF runs the script, so check the document again there.
    format!(
        r#"(() => {{
    if (!location.href.startsWith("{URL_PREFIX}")) return;
    const apply = () => document.documentElement.style.setProperty("--watra-background", "{background}");
    if (document.documentElement) apply();
    else document.addEventListener("DOMContentLoaded", apply, {{once: true}});
}})();"#,
    )
}

fn escape_html(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

#[cfg(test)]
mod tests {
    use super::{is_new_tab_url, url};
    use crate::localization::Localization;
    use crate::space_appearance::SpaceTheme;
    use std::str::FromStr;
    use unic_langid::LanguageIdentifier;

    #[test]
    fn embeds_the_new_tab_page_as_a_safe_data_url() {
        let localization = Localization::for_locale(LanguageIdentifier::from_str("en-US").unwrap());
        let page_url = url(&localization, SpaceTheme::Slate.background(), false);

        let private = url(&localization, SpaceTheme::Lavender.background(), true);
        assert!(is_new_tab_url(&private));
        assert!(private.contains("Private%20Space"));
        assert!(private.contains("Downloaded%20files"));
        assert!(!page_url.contains("Private%20Space"));
        assert!(is_new_tab_url(&page_url));
        assert!(page_url.contains("%3C%21doctype%20html%3E"));
        assert!(!is_new_tab_url(
            "data:text/html;charset=utf-8,<p>Other page</p>"
        ));
        assert!(page_url.contains("https%3A%2F%2Fwww.google.com"));
        assert!(page_url.contains("https%3A%2F%2Fwww.youtube.com"));
        assert!(page_url.contains("https%3A%2F%2Fwww.wikipedia.org"));
        assert!(page_url.contains(&format!("%23{:06x}", SpaceTheme::Slate.background())));
    }
}
