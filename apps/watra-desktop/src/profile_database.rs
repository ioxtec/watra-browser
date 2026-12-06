use rusqlite::{Connection, OpenFlags};
use std::path::Path;

pub(crate) fn open(path: &Path) -> rusqlite::Result<Connection> {
    #[cfg(unix)]
    let path = {
        use crate::session_store::{checked_profile_file_metadata, profile_file_options};
        use std::{fs, os::unix::fs::PermissionsExt};
        let parent = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let name = path
            .file_name()
            .ok_or(rusqlite::Error::InvalidPath(path.to_owned()))?;
        // SQLite rejects symlinked path components, including macOS's /var alias.
        let path = fs::canonicalize(parent)
            .map_err(|error| rusqlite::Error::ToSqlConversionFailure(Box::new(error)))?
            .join(name);
        profile_file_options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)
            .and_then(|file| {
                checked_profile_file_metadata(&file)?;
                file.set_permissions(std::fs::Permissions::from_mode(0o600))
            })
            .map_err(|error| rusqlite::Error::ToSqlConversionFailure(Box::new(error)))?;
        path
    };
    Connection::open_with_flags(path, OpenFlags::default() | OpenFlags::SQLITE_OPEN_NOFOLLOW)
}
