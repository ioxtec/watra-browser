use super::super::{AddResult, BookmarkStore, MAX_URL_BYTES};
use crate::{address_input::web_url_without_user_info, session_store::valid_space_name};
use pulldown_cmark::{Event, HeadingLevel, Parser, Tag, TagEnd};
use scraper::{Element, ElementRef, Html, Selector};
use serde::Deserialize;
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    io::{self, BufRead, BufReader, Read, Seek},
    path::Path,
};
use watra_engine_api::MAX_PAGE_TITLE_CHARS;

const MAX_FILE_BYTES: u64 = 8 * 1024 * 1024;
const MAX_ARCHIVE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_BOOKMARKS: usize = 10_000;

#[derive(Debug, PartialEq, Eq)]
pub(in crate::bookmarks) struct ImportedBookmark {
    url: String,
    title: String,
    folder: Option<String>,
}

#[derive(Deserialize)]
struct ChromeBookmarks {
    roots: std::collections::BTreeMap<String, ChromeEntry>,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum ChromeEntry {
    Folder {
        name: String,
        children: Vec<ChromeEntry>,
    },
    Url {
        name: String,
        url: String,
    },
    #[serde(other)]
    Unknown,
}

pub(in crate::bookmarks) fn read_bookmarks(path: &Path) -> io::Result<Vec<ImportedBookmark>> {
    let metadata = fs::metadata(path)?;
    if !metadata.is_file() || metadata.len() > MAX_ARCHIVE_BYTES {
        return Err(invalid("Expected a bookmarks file of at most 64 MiB"));
    }
    let mut input = BufReader::new(File::open(path)?);
    if input.fill_buf()?.starts_with(b"PK\x03\x04") {
        return parse_safari_archive(input);
    }
    let text = read_text(input)?;
    let text = text.trim_start_matches('\u{feff}').trim_start();
    if path
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("md"))
    {
        return parse_arc_markdown(text);
    }
    if text.starts_with('<') {
        return parse_html(text);
    }
    if text.starts_with('{') {
        let chrome = serde_json::from_str::<ChromeBookmarks>(text)?;
        return parse_chrome(chrome);
    }
    Err(invalid("Unsupported bookmarks format"))
}

fn read_text(input: impl Read) -> io::Result<String> {
    let mut text = String::new();
    input.take(MAX_FILE_BYTES + 1).read_to_string(&mut text)?;
    if text.len() as u64 > MAX_FILE_BYTES {
        return Err(invalid("Bookmarks file exceeds 8 MiB"));
    }
    Ok(text)
}

fn parse_safari_archive(input: impl Read + Seek) -> io::Result<Vec<ImportedBookmark>> {
    let mut archive = zip::ZipArchive::new(input)?;
    // Safari localizes the filename. Its bookmarks file is the only HTML file in the export.
    let filename = {
        let mut candidates = archive.file_names().filter_map(Result::ok).filter(|name| {
            Path::new(name.as_ref())
                .extension()
                .and_then(|extension| extension.to_str())
                .is_some_and(|extension| extension.eq_ignore_ascii_case("html"))
        });
        let filename = candidates
            .next()
            .ok_or_else(|| invalid("Safari archive has no bookmarks HTML"))?
            .into_owned();
        if candidates.next().is_some() {
            return Err(invalid("Safari archive contains multiple HTML files"));
        }
        filename
    };
    let options = zip::ZipReadOptions::new().enforce_header_consistency(true);
    let entry = archive.by_name_with_options(&filename, options)?;
    if !entry.is_file() || entry.is_symlink() || entry.size() > MAX_FILE_BYTES {
        return Err(invalid("Invalid Safari bookmarks file"));
    }
    let text = read_text(entry)?;
    parse_html(&text)
}

fn parse_arc_markdown(text: &str) -> io::Result<Vec<ImportedBookmark>> {
    let mut headings = Vec::<(HeadingLevel, String)>::new();
    let mut heading = None;
    let mut link = None;
    let mut bookmarks = Vec::new();
    for event in Parser::new(text) {
        match event {
            Event::Start(Tag::Heading { level, .. }) => heading = Some((level, String::new())),
            Event::End(TagEnd::Heading(_)) => {
                if let Some((level, label)) = heading.take()
                    && !label.trim().eq_ignore_ascii_case("Arc Data Export")
                {
                    headings.retain(|(previous, _)| *previous < level);
                    headings.push((level, label));
                }
            }
            Event::Start(Tag::Link { dest_url, .. }) => {
                link = Some((dest_url, String::new()));
            }
            Event::End(TagEnd::Link) => {
                if let Some((url, label)) = link.take() {
                    let path: Vec<_> = headings.iter().map(|(_, label)| label.clone()).collect();
                    push_bookmark(&mut bookmarks, &url, label.chars(), &path)?;
                }
            }
            Event::Text(text) | Event::Code(text) => {
                if let Some((_, label)) = &mut heading {
                    label.push_str(&text);
                }
                if let Some((_, label)) = &mut link {
                    label.push_str(&text);
                }
            }
            _ => {}
        }
    }
    Ok(bookmarks)
}

fn parse_html(text: &str) -> io::Result<Vec<ImportedBookmark>> {
    let document = Html::parse_document(text);
    let links = Selector::parse("dl a[href]").expect("fixed bookmark selector");
    let mut bookmarks = Vec::new();
    for link in document.select(&links) {
        let Some(url) = link.attr("href") else {
            continue;
        };
        let mut path: Vec<_> = link
            .ancestors()
            .filter_map(ElementRef::wrap)
            .filter(|element| element.value().name() == "dl")
            .filter_map(folder_name)
            .collect();
        path.reverse();
        push_bookmark(&mut bookmarks, url, link.text().flat_map(str::chars), &path)?;
    }
    Ok(bookmarks)
}

fn folder_name(list: ElementRef<'_>) -> Option<String> {
    let heading_of = |element: ElementRef<'_>| {
        if element.value().name() == "h3" {
            return Some(element.text().collect::<String>());
        }
        if element.value().name() == "dt" {
            return element
                .child_elements()
                .find(|child| child.value().name() == "h3")
                .map(|child| child.text().collect());
        }
        None
    };
    list.prev_sibling_element()
        .and_then(heading_of)
        .or_else(|| {
            list.parent()
                .and_then(ElementRef::wrap)
                .and_then(heading_of)
        })
}

fn parse_chrome(chrome: ChromeBookmarks) -> io::Result<Vec<ImportedBookmark>> {
    fn append(
        entry: ChromeEntry,
        path: &mut Vec<String>,
        output: &mut Vec<ImportedBookmark>,
    ) -> io::Result<()> {
        match entry {
            ChromeEntry::Folder { name, children } => {
                path.push(name);
                for child in children {
                    append(child, path, output)?;
                }
                path.pop();
            }
            ChromeEntry::Url { name, url } => push_bookmark(output, &url, name.chars(), path)?,
            ChromeEntry::Unknown => {}
        }
        Ok(())
    }

    let mut bookmarks = Vec::new();
    let mut path = Vec::new();
    for entry in chrome.roots.into_values() {
        append(entry, &mut path, &mut bookmarks)?;
    }
    Ok(bookmarks)
}

fn push_bookmark(
    bookmarks: &mut Vec<ImportedBookmark>,
    raw_url: &str,
    title: impl Iterator<Item = char>,
    path: &[String],
) -> io::Result<()> {
    if raw_url.len() > MAX_URL_BYTES {
        return Ok(());
    }
    let Some(url) = web_url_without_user_info(raw_url) else {
        return Ok(());
    };
    if bookmarks.len() == MAX_BOOKMARKS {
        return Err(invalid("Bookmarks file contains more than 10,000 links"));
    }
    let title: String = title.take(MAX_PAGE_TITLE_CHARS).collect();
    let names = path
        .iter()
        .map(|name| name.trim())
        .filter(|name| !name.is_empty() && !name.chars().any(char::is_control));
    let joined = names.collect::<Vec<_>>().join(" / ");
    let folder = if valid_space_name(&joined) {
        Some(joined)
    } else {
        path.last()
            .map(|name| name.trim())
            .filter(|name| valid_space_name(name) && !name.chars().any(char::is_control))
            .map(str::to_owned)
    };
    bookmarks.push(ImportedBookmark {
        url: url.into(),
        title: title.trim().to_owned(),
        folder,
    });
    Ok(())
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

impl BookmarkStore {
    pub(in crate::bookmarks) fn import_bookmarks(
        &self,
        space: &str,
        bookmarks: Vec<ImportedBookmark>,
    ) -> rusqlite::Result<usize> {
        let transaction = self.connection.unchecked_transaction()?;
        let mut urls: HashSet<_> = self.list(space)?.into_iter().map(|item| item.url).collect();
        let mut folders: HashMap<_, _> = self
            .folders(space)?
            .into_iter()
            .map(|folder| (folder.name, folder.id))
            .collect();
        let mut added = 0;
        for bookmark in bookmarks {
            if !urls.insert(bookmark.url.clone()) {
                continue;
            }
            let folder_id = if let Some(name) = bookmark.folder {
                let id = match folders.entry(name) {
                    std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
                    std::collections::hash_map::Entry::Vacant(entry) => {
                        let id = self.create_folder(space, entry.key())?;
                        entry.insert(id)
                    }
                };
                Some(id.as_str())
            } else {
                None
            };
            if self.add_to_folder(space, &bookmark.url, &bookmark.title, folder_id)?
                == AddResult::Added
            {
                added += 1;
            }
        }
        transaction.commit()?;
        Ok(added)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        ChromeBookmarks, ImportedBookmark, parse_arc_markdown, parse_chrome, parse_html,
        parse_safari_archive,
    };
    use std::io::{Cursor, Write};

    #[test]
    fn parses_netscape_folders_and_only_http_links() {
        let html = r#"<!DOCTYPE NETSCAPE-Bookmark-file-1>
            <DL><p><DT><H3>Work &amp; notes</H3><DL><p>
            <DT><A HREF="https://example.test/?x=1&amp;y=2">One &lt;two&gt;</A>
            <DT><A HREF="javascript:alert(1)">Invalid</A></DL><p>
            <DT><A HREF="https://example.test/">Unfiled</A></DL><p>"#;
        assert_eq!(
            parse_html(html).unwrap(),
            [
                ImportedBookmark {
                    url: "https://example.test/?x=1&y=2".into(),
                    title: "One <two>".into(),
                    folder: Some("Work & notes".into()),
                },
                ImportedBookmark {
                    url: "https://example.test/".into(),
                    title: "Unfiled".into(),
                    folder: None,
                }
            ]
        );
    }

    #[test]
    fn imports_arc_markdown_sections_and_autolinks() {
        let bookmarks = parse_arc_markdown(
            "# Arc Data Export\n\n## Work\n\n### Pinned\n\n- [Example](https://example.test/a)\n- <https://example.test/b>\n",
        ).unwrap();
        assert_eq!(bookmarks.len(), 2);
        assert_eq!(bookmarks[0].folder.as_deref(), Some("Work / Pinned"));
        assert_eq!(bookmarks[1].url, "https://example.test/b");
    }

    #[test]
    fn safari_archive_reads_only_the_bookmarks_file() {
        let mut archive = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        archive.start_file("Passwords.csv", options).unwrap();
        archive
            .write_all(b"Saved credentials are out of scope")
            .unwrap();
        archive.start_file("Signets.html", options).unwrap();
        archive
            .write_all(b"<DL><DT><A HREF='https://example.test'>Example</A></DL>")
            .unwrap();
        let data = archive.finish().unwrap();
        let bookmarks = parse_safari_archive(Cursor::new(data.into_inner())).unwrap();
        assert_eq!(bookmarks.len(), 1);
        assert_eq!(bookmarks[0].url, "https://example.test/");
    }

    #[test]
    fn imports_chrome_folders_without_url_user_information() {
        let chrome: ChromeBookmarks = serde_json::from_str(
            r#"{"roots":{"bookmark_bar":{
            "type":"folder","name":"Toolbar","children":[{"type":"folder","name":"Work","children":[
                {"type":"url","name":"One","url":"https://user:pass@example.test"}
            ]}]}}}"#,
        )
        .unwrap();
        let bookmarks = parse_chrome(chrome).unwrap();
        assert_eq!(bookmarks[0].folder.as_deref(), Some("Toolbar / Work"));
        assert_eq!(bookmarks[0].url, "https://example.test/");
    }
}
