//! Best-effort discovery only. CEF owns the live database and all deletions.
use crate::site_data::origin;
use rusqlite::{Connection, OpenFlags};
use std::{
    ffi::CString,
    fs,
    os::unix::{ffi::OsStrExt, fs::MetadataExt},
    path::Path,
};
use uuid::Uuid;

pub(super) fn read(space: &Path) -> Option<Vec<String>> {
    let dir = space.join("WebStorage");
    let source = dir.join("QuotaManager");
    if !fs::symlink_metadata(space).ok()?.is_dir() || !fs::symlink_metadata(&dir).ok()?.is_dir() {
        return None;
    }
    let metadata = fs::symlink_metadata(&source).ok()?;
    if !metadata.is_file() || metadata.nlink() != 1 || metadata.len() > 64 * 1024 * 1024 {
        return None;
    }

    // Cloning does not open or release any of Chromium's SQLite file locks.
    let copy = dir.join(format!(".watra-{}", Uuid::new_v4()));
    clone_database(&source, &copy)?;
    let connection = open_snapshot(&copy);
    fs::remove_file(&copy).ok()?;
    let connection = connection?;
    let mut statement = connection.prepare(
        "SELECT DISTINCT storage_key FROM buckets WHERE length(storage_key) <= 2048 LIMIT 10000"
    ).ok()?;
    let rows = statement
        .query_map([], |row| row.get::<_, String>(0))
        .ok()?;
    Some(
        rows.filter_map(|row| {
            let key = row.ok()?;
            let site = origin(&key)?;
            // Do not attribute partitioned third-party storage to an unrelated origin.
            (key == site || key == format!("{site}/")).then_some(site)
        })
        .collect(),
    )
}

#[allow(unsafe_code)]
fn clone_database(source: &Path, copy: &Path) -> Option<()> {
    let source = CString::new(source.as_os_str().as_bytes()).ok()?;
    let copy = CString::new(copy.as_os_str().as_bytes()).ok()?;
    const CLONE_NOFOLLOW_ANY: u32 = 0x0008;
    // SAFETY: Both NUL-terminated paths live through this synchronous call.
    let result = unsafe { libc::clonefile(source.as_ptr(), copy.as_ptr(), CLONE_NOFOLLOW_ANY) };
    (result == 0).then_some(())
}

fn open_snapshot(path: &Path) -> Option<Connection> {
    let mut uri = url::Url::from_file_path(path).ok()?;
    uri.set_query(Some("immutable=1"));
    Connection::open_with_flags(
        uri.as_str(),
        OpenFlags::SQLITE_OPEN_READ_ONLY
            | OpenFlags::SQLITE_OPEN_URI
            | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )
    .ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reads_only_first_party_web_origins_without_changing_the_database() {
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(Uuid::new_v4().to_string());
        let dir = root.join("WebStorage");
        fs::create_dir_all(&dir).unwrap();
        let db = dir.join("QuotaManager");
        let connection = Connection::open(&db).unwrap();
        connection
            .execute_batch(
                "CREATE TABLE buckets(storage_key TEXT);
            INSERT INTO buckets VALUES ('https://offline.example/'), ('file:///tmp/'),
                ('https://embed.example/^0https://site.example'), ('https://offline.example/');",
            )
            .unwrap();
        let original = fs::read(&db).unwrap();
        assert_eq!(read(&root).unwrap(), ["https://offline.example"]);
        assert_eq!(fs::read(&db).unwrap(), original);
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        drop(connection);
        fs::remove_dir_all(root).unwrap();
    }
}
