use super::{BrowserShell, bounded_title};
use crate::address_input::web_url_without_user_info;

#[derive(Clone, Copy)]
pub(crate) enum LinkFormat {
    Url,
    Markdown,
}

impl BrowserShell {
    pub(crate) fn page_link(&self, format: LinkFormat) -> Option<String> {
        let page = self.navigation_state()?;
        let url = page.url.as_deref()?;
        let title = page
            .title
            .as_deref()
            .or_else(|| {
                self.tabs
                    .iter()
                    .find(|tab| tab.id == self.active_tab && self.address_editor_url == url)
                    .map(|tab| tab.title.as_str())
            })
            .map(bounded_title)
            .unwrap_or_default();
        format_page_link(url, &title, format)
    }

    pub(crate) fn space_tab_links(&self) -> Option<String> {
        let pinned = self.tabs.iter().filter(|tab| tab.pinned_url.is_some());
        let regular = self.tabs.iter().filter(|tab| tab.pinned_url.is_none());
        let tabs = pinned.chain(regular).filter_map(|tab| {
            let url = self.page_url_for_tab(tab)?;
            Some((url, tab.title.as_str()))
        });
        format_space_links(self.active_space_name(), tabs)
    }
}

fn format_space_links<'a>(
    name: &str,
    tabs: impl IntoIterator<Item = (String, &'a str)>,
) -> Option<String> {
    let mut links = tabs
        .into_iter()
        .filter_map(|(url, title)| format_page_link(&url, title, LinkFormat::Markdown));
    let first = links.next()?;
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let heading = escape_markdown_label(&name).replace('#', "\\#");
    let mut text = format!("# {heading}\n\n- {first}\n");
    for link in links {
        text.push_str("- ");
        text.push_str(&link);
        text.push('\n');
    }
    Some(text)
}

fn format_page_link(address: &str, title: &str, format: LinkFormat) -> Option<String> {
    let url = web_url_without_user_info(address)?;
    match format {
        LinkFormat::Url => Some(url.into()),
        LinkFormat::Markdown => {
            let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
            let title = if title.is_empty() {
                url.host_str()?
            } else {
                &title
            };
            let label = escape_markdown_label(title);
            let destination = url
                .as_str()
                .replace('&', "&amp;")
                .replace('\\', "%5C")
                .replace('<', "%3C")
                .replace('>', "%3E");
            Some(format!("[{label}](<{destination}>)"))
        }
    }
}

fn escape_markdown_label(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        if matches!(
            character,
            '\\' | '[' | ']' | '*' | '_' | '`' | '<' | '>' | '&'
        ) {
            escaped.push('\\');
        }
        escaped.push(character);
    }
    escaped
}

impl BrowserShell {
    pub(crate) fn tab_groups_markdown(&self) -> Option<String> {
        if self.tab_groups.is_empty() {
            return None;
        }
        let mut links = std::collections::HashMap::<&str, Vec<String>>::new();
        for tab in &self.tabs {
            if let Some(group) = tab.group_id.as_deref()
                && let Some(url) = self.page_url_for_tab(tab)
                && let Some(link) = format_page_link(&url, &tab.title, LinkFormat::Markdown)
            {
                links.entry(group).or_default().push(link);
            }
        }
        let mut output = String::new();
        for group in &self.tab_groups {
            if !output.is_empty() {
                output.push('\n');
            }
            output.push_str("## ");
            let title = group.name.split_whitespace().collect::<Vec<_>>().join(" ");
            output.push_str(&escape_markdown_label(&title).replace('#', "\\#"));
            output.push_str("\n\n");
            for link in links.remove(group.id.as_str()).unwrap_or_default() {
                output.push_str("- ");
                output.push_str(&link);
                output.push('\n');
            }
        }
        Some(output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copying_a_url_removes_user_info_and_keeps_its_query_and_fragment() {
        assert_eq!(
            format_page_link(
                "https://someone:password@example.com/a?view=1#heading",
                "Example",
                LinkFormat::Url,
            )
            .as_deref(),
            Some("https://example.com/a?view=1#heading")
        );
        assert!(format_page_link("data:text/html,test", "New tab", LinkFormat::Url).is_none());
    }

    #[test]
    fn copying_a_markdown_link_escapes_the_page_title_and_destination() {
        assert_eq!(
            format_page_link(
                "https://example.com/a(b)?label=&copy;&path=\\",
                "  Page [name]\n _notes_ & <more>  ",
                LinkFormat::Markdown,
            )
            .as_deref(),
            Some(
                r"[Page \[name\] \_notes\_ \& \<more\>](<https://example.com/a(b)?label=&amp;copy;&amp;path=%5C>)"
            )
        );
        assert_eq!(
            format_page_link("https://example.com/", "  ", LinkFormat::Markdown).as_deref(),
            Some("[example.com](<https://example.com/>)")
        );
    }

    #[test]
    fn copying_space_tabs_keeps_link_order_and_escapes_the_space_name() {
        let tabs = [
            ("https://user@docs.example/a?view=1#heading".into(), "First"),
            ("about:blank".into(), "Blank"),
            ("https://docs.example/b".into(), "Second [tab]"),
        ];
        let output = format_space_links("R&D [notes]\n#", tabs).unwrap();
        assert_eq!(
            output,
            concat!(
                "# R\\&D \\[notes\\] \\#\n\n",
                "- [First](<https://docs.example/a?view=1#heading>)\n",
                "- [Second \\[tab\\]](<https://docs.example/b>)\n"
            )
        );
    }

    #[test]
    fn copying_an_empty_space_produces_no_clipboard_text() {
        assert!(format_space_links("Default", [("about:blank".into(), "Blank")]).is_none());
    }
}
