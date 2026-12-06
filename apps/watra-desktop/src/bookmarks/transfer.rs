pub(super) mod import;

use super::{Bookmark, folders::Folder};
use crate::address_input::web_url_without_user_info;
use std::{
    collections::HashMap,
    fs::{self, OpenOptions},
    io::{self, Write},
    path::Path,
};
use uuid::Uuid;

pub(super) fn export_html(bookmarks: &[Bookmark], folders: &[Folder]) -> Vec<u8> {
    let mut html = String::from(
        "<!DOCTYPE NETSCAPE-Bookmark-file-1>\n\
         <META HTTP-EQUIV=\"Content-Type\" CONTENT=\"text/html; charset=UTF-8\">\n\
         <TITLE>Bookmarks</TITLE>\n<H1>Bookmarks</H1>\n<DL><p>\n",
    );
    let mut by_folder: HashMap<_, Vec<_>> = folders
        .iter()
        .map(|folder| (folder.id.as_str(), Vec::new()))
        .collect();
    let mut unfiled = Vec::new();
    for bookmark in bookmarks {
        if let Some(folder) = bookmark
            .folder_id
            .as_deref()
            .and_then(|id| by_folder.get_mut(id))
        {
            folder.push(bookmark);
        } else {
            unfiled.push(bookmark);
        }
    }
    for folder in folders {
        html.push_str("    <DT><H3>");
        escape(&mut html, &folder.name);
        html.push_str("</H3>\n    <DL><p>\n");
        for bookmark in &by_folder[folder.id.as_str()] {
            append_bookmark(&mut html, bookmark);
        }
        html.push_str("    </DL><p>\n");
    }
    for bookmark in unfiled {
        append_bookmark(&mut html, bookmark);
    }
    html.push_str("</DL><p>\n");
    html.into_bytes()
}

fn append_bookmark(html: &mut String, bookmark: &Bookmark) {
    let Some(url) = web_url_without_user_info(&bookmark.url) else {
        return;
    };
    html.push_str("        <DT><A HREF=\"");
    escape(html, url.as_str());
    html.push_str("\">");
    escape(html, &bookmark.title);
    html.push_str("</A>\n");
}

fn escape(html: &mut String, text: &str) {
    for character in text.chars() {
        match character {
            '&' => html.push_str("&amp;"),
            '<' => html.push_str("&lt;"),
            '>' => html.push_str("&gt;"),
            '"' => html.push_str("&quot;"),
            _ => html.push(character),
        }
    }
}

pub(super) fn write_html(destination: &Path, html: &[u8]) -> io::Result<()> {
    let parent = destination
        .parent()
        .ok_or_else(|| io::Error::other("Missing bookmark export directory"))?;
    let staging = parent.join(format!(".watra-bookmarks-{}.tmp", Uuid::new_v4()));
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&staging)?;
    let result = file
        .write_all(html)
        .and_then(|()| file.sync_all())
        .and_then(|()| fs::rename(&staging, destination));
    if result.is_err() {
        let _ = fs::remove_file(staging);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::{Bookmark, Folder, export_html};

    #[test]
    fn exports_folder_structure_and_escapes_titles_and_links() {
        let folders = [Folder {
            id: "folder".into(),
            name: "R&D <2026>".into(),
        }];
        let bookmarks = [
            Bookmark {
                id: "article".into(),
                title: "Test </A>".into(),
                url: "https://example.test/?one=1&two=2".into(),
                folder_id: Some("folder".into()),
            },
            Bookmark {
                id: "invalid".into(),
                title: "Blocked link".into(),
                url: "javascript:alert(1)".into(),
                folder_id: None,
            },
        ];
        let html = String::from_utf8(export_html(&bookmarks, &folders)).unwrap();
        assert!(html.contains("<H3>R&amp;D &lt;2026&gt;</H3>"));
        assert!(
            html.contains("HREF=\"https://example.test/?one=1&amp;two=2\">Test &lt;/A&gt;</A>")
        );
        assert!(!html.contains("Blocked link"));
    }
}
