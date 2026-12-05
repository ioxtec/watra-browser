use super::BookmarkStore;
use rusqlite::params;
use uuid::Uuid;

pub(super) struct Folder {
    pub(super) id: String,
    pub(super) name: String,
}

impl BookmarkStore {
    pub(super) fn folders(&self, space: &str) -> rusqlite::Result<Vec<Folder>> {
        let mut query = self.connection.prepare_cached(
            "SELECT id, name FROM bookmark_folders
             WHERE profile_id = ?1 AND space_id = ?2 ORDER BY name COLLATE NOCASE, id",
        )?;
        query
            .query_map(params![self.profile_id, space], |row| {
                Ok(Folder {
                    id: row.get(0)?,
                    name: row.get(1)?,
                })
            })?
            .collect()
    }

    pub(super) fn create_folder(&self, space: &str, name: &str) -> rusqlite::Result<String> {
        let id = Uuid::new_v4().to_string();
        self.connection.execute(
            "INSERT INTO bookmark_folders (profile_id, space_id, id, name) VALUES (?1, ?2, ?3, ?4)",
            params![self.profile_id, space, id, name],
        )?;
        Ok(id)
    }

    pub(super) fn rename_folder(&self, space: &str, id: &str, name: &str) -> rusqlite::Result<()> {
        self.connection.execute(
            "UPDATE bookmark_folders SET name = ?1
             WHERE profile_id = ?2 AND space_id = ?3 AND id = ?4",
            params![name, self.profile_id, space, id],
        )?;
        Ok(())
    }

    pub(super) fn move_bookmark(
        &self,
        space: &str,
        bookmark_id: &str,
        folder: Option<&str>,
    ) -> rusqlite::Result<()> {
        self.connection.execute(
            "UPDATE bookmarks SET folder_id = ?1
             WHERE profile_id = ?2 AND space_id = ?3 AND id = ?4",
            params![folder, self.profile_id, space, bookmark_id],
        )?;
        Ok(())
    }

    pub(super) fn remove_folder(&self, space: &str, id: &str) -> rusqlite::Result<()> {
        // Keep the bookmarks in the Space when removing their folder.
        let transaction = self.connection.unchecked_transaction()?;
        transaction.execute(
            "UPDATE bookmarks SET folder_id = NULL
             WHERE profile_id = ?1 AND space_id = ?2 AND folder_id = ?3",
            params![self.profile_id, space, id],
        )?;
        transaction.execute(
            "DELETE FROM bookmark_folders WHERE profile_id = ?1 AND space_id = ?2 AND id = ?3",
            params![self.profile_id, space, id],
        )?;
        transaction.commit()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{env, fs};

    #[test]
    fn folders_are_space_local_and_removing_a_folder_keeps_its_bookmarks() {
        let directory = env::temp_dir().join(format!("watra-bookmark-folders-{}", Uuid::new_v4()));
        fs::create_dir(&directory).unwrap();
        let path = directory.join("Bookmarks.sqlite3");
        let store = BookmarkStore::open(&path, "profile").unwrap();
        let research = store.create_folder("work", "Research").unwrap();
        let reading = store.create_folder("home", "Reading").unwrap();
        store
            .add("work", "https://example.org/article", "Article")
            .unwrap();
        let id = store.list("work").unwrap().pop().unwrap().id;
        assert!(store.move_bookmark("work", &id, Some(&reading)).is_err());
        assert_eq!(store.list("work").unwrap()[0].folder_id, None);
        store.move_bookmark("work", &id, Some(&research)).unwrap();
        store
            .rename_folder("home", &research, "Foreign folder")
            .unwrap();
        store.remove_folder("home", &research).unwrap();
        assert_eq!(store.folders("work").unwrap()[0].name, "Research");
        drop(store);

        let store = BookmarkStore::open(&path, "profile").unwrap();
        assert_eq!(
            store.list("work").unwrap()[0].folder_id.as_deref(),
            Some(research.as_str())
        );
        store.remove_folder("work", &research).unwrap();
        assert!(store.folders("work").unwrap().is_empty());
        assert_eq!(store.list("work").unwrap()[0].id, id);
        assert_eq!(store.list("work").unwrap()[0].folder_id, None);
        assert_eq!(store.folders("home").unwrap()[0].id, reading);
        drop(store);
        fs::remove_dir_all(&directory).unwrap();
    }
}
