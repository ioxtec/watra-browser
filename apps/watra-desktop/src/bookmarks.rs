use crate::{address_input::web_url_without_user_info, profile_database};
use rusqlite::{Connection, params};
use std::{path::Path, time::Duration};
use uuid::Uuid;
use watra_engine_api::MAX_PAGE_TITLE_CHARS;

const MAX_URL_BYTES: usize = 8192;

struct Bookmark {
    id: String,
    title: String,
    url: String,
    folder_id: Option<String>,
}

pub(crate) struct BookmarkStore {
    connection: Connection,
    profile_id: String,
}

#[derive(Debug, PartialEq, Eq)]
enum AddResult {
    Added,
    AlreadySaved,
    InvalidAddress,
}

impl BookmarkStore {
    pub(crate) fn open(path: &Path, profile_id: &str) -> rusqlite::Result<Self> {
        let connection = profile_database::open(path)?;
        connection.busy_timeout(Duration::from_secs(2))?;
        let version: u32 = connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
        if version > 1 {
            return Err(rusqlite::Error::InvalidQuery);
        }
        connection.execute_batch(
            "PRAGMA foreign_keys = ON;
             BEGIN;
             CREATE TABLE IF NOT EXISTS bookmark_folders (
                profile_id TEXT NOT NULL,
                space_id TEXT NOT NULL,
                id TEXT NOT NULL,
                name TEXT NOT NULL,
                PRIMARY KEY (profile_id, space_id, id)
             );
             CREATE TABLE IF NOT EXISTS bookmarks (
                id TEXT PRIMARY KEY NOT NULL,
                profile_id TEXT NOT NULL,
                space_id TEXT NOT NULL,
                url TEXT NOT NULL,
                title TEXT NOT NULL,
                folder_id TEXT,
                UNIQUE (profile_id, space_id, url),
                FOREIGN KEY (profile_id, space_id, folder_id)
                    REFERENCES bookmark_folders (profile_id, space_id, id)
             );
             PRAGMA user_version = 1;
             COMMIT;",
        )?;
        Ok(Self {
            connection,
            profile_id: profile_id.to_owned(),
        })
    }

    fn add(&self, space: &str, address: &str, page_title: &str) -> rusqlite::Result<AddResult> {
        let Some(url) = web_url_without_user_info(address) else {
            return Ok(AddResult::InvalidAddress);
        };
        if url.as_str().len() > MAX_URL_BYTES {
            return Ok(AddResult::InvalidAddress);
        }
        let title = page_title.trim();
        let title = if title.is_empty() {
            url.host_str().unwrap_or_default()
        } else {
            title
        };
        let title: String = title
            .chars()
            .take(MAX_PAGE_TITLE_CHARS)
            .map(|character| {
                if character.is_control() {
                    ' '
                } else {
                    character
                }
            })
            .collect();
        let count = self.connection.execute(
            "INSERT INTO bookmarks (id, profile_id, space_id, url, title)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT (profile_id, space_id, url) DO NOTHING",
            params![
                Uuid::new_v4().to_string(),
                self.profile_id,
                space,
                url.as_str(),
                title
            ],
        )?;
        Ok(if count == 0 {
            AddResult::AlreadySaved
        } else {
            AddResult::Added
        })
    }

    fn list(&self, space: &str) -> rusqlite::Result<Vec<Bookmark>> {
        let mut query = self.connection.prepare_cached(
            "SELECT id, title, url, folder_id FROM bookmarks
             WHERE profile_id = ?1 AND space_id = ?2 ORDER BY rowid DESC",
        )?;
        query
            .query_map(params![self.profile_id, space], |row| {
                Ok(Bookmark {
                    id: row.get(0)?,
                    title: row.get(1)?,
                    url: row.get(2)?,
                    folder_id: row.get(3)?,
                })
            })?
            .collect()
    }

    fn rename(&self, space: &str, id: &str, title: &str) -> rusqlite::Result<()> {
        self.connection.execute(
            "UPDATE bookmarks SET title = ?1 WHERE profile_id = ?2 AND space_id = ?3 AND id = ?4",
            params![title, self.profile_id, space, id],
        )?;
        Ok(())
    }

    fn remove(&self, space: &str, id: &str) -> rusqlite::Result<()> {
        self.connection.execute(
            "DELETE FROM bookmarks WHERE profile_id = ?1 AND space_id = ?2 AND id = ?3",
            params![self.profile_id, space, id],
        )?;
        Ok(())
    }
}

mod folders;
mod window;

pub(crate) use window::open;

#[cfg(test)]
mod tests {
    use super::*;
    use std::{env, fs};

    #[test]
    fn bookmarks_persist_with_scoped_deduplication_and_deletion() {
        let directory = env::temp_dir().join(format!("watra-bookmarks-{}", Uuid::new_v4()));
        fs::create_dir(&directory).unwrap();
        let path = directory.join("Bookmarks.sqlite3");
        let store = BookmarkStore::open(&path, "original-profile").unwrap();
        let canonical = "https://example.org/article?view=1#notes";
        let mut address = url::Url::parse(canonical).unwrap();
        address.set_username("sample-user").unwrap();
        address.set_password(Some("sample-password")).unwrap();
        assert_eq!(
            store.add("work", address.as_str(), "Research").unwrap(),
            AddResult::Added
        );
        assert_eq!(
            store.add("work", canonical, "Duplicate").unwrap(),
            AddResult::AlreadySaved
        );
        assert_eq!(
            store.add("home", canonical, "Read later").unwrap(),
            AddResult::Added
        );
        assert_eq!(
            store.add("home", "file:///tmp/private", "File").unwrap(),
            AddResult::InvalidAddress
        );
        let bookmark = store.list("work").unwrap().pop().unwrap();
        assert_eq!(bookmark.title, "Research");
        assert_eq!(bookmark.url, canonical);
        store
            .rename("home", &bookmark.id, "Foreign bookmark title")
            .unwrap();
        store.remove("home", &bookmark.id).unwrap();
        assert_eq!(store.list("home").unwrap().len(), 1);
        drop(store);

        let other = BookmarkStore::open(&path, "other-profile").unwrap();
        assert!(other.list("work").unwrap().is_empty());
        other.remove("work", &bookmark.id).unwrap();
        drop(other);
        let reopened = BookmarkStore::open(&path, "original-profile").unwrap();
        assert_eq!(reopened.list("work").unwrap()[0].id, bookmark.id);
        assert_eq!(reopened.list("work").unwrap()[0].title, "Research");
        reopened.rename("work", &bookmark.id, "New title").unwrap();
        assert_eq!(reopened.list("work").unwrap()[0].title, "New title");
        reopened.remove("work", &bookmark.id).unwrap();
        assert!(reopened.list("work").unwrap().is_empty());
        assert_eq!(reopened.list("home").unwrap().len(), 1);
        drop(reopened);
        fs::remove_dir_all(&directory).unwrap();
    }
}
