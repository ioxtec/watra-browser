use crate::session_store::{
    checked_profile_file_metadata, private_directory, profile_file_options,
};
use std::{
    env,
    fs::File,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
    time::{SystemTime, UNIX_EPOCH},
};

static LOG_FILE: OnceLock<Mutex<File>> = OnceLock::new();
const MAX_LOG_BYTES: u64 = 2 * 1024 * 1024;

pub(crate) fn initialize(directory: Option<PathBuf>) -> io::Result<PathBuf> {
    let directory = directory.unwrap_or_else(log_directory);
    let path = directory.join("watra.log");
    let file = open_log_file(&path)?;
    let _ = LOG_FILE.set(Mutex::new(file));

    let previous_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let location = info
            .location()
            .map(|location| format!("{}:{}", location.file(), location.line()))
            .unwrap_or_else(|| "unknown".to_string());
        event(&format!("panic location={location}"));
        previous_hook(info);
    }));

    event("diagnostics.initialized");
    Ok(path)
}

fn open_log_file(path: &Path) -> io::Result<File> {
    let directory = path.parent().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "log path has no parent directory",
        )
    })?;
    private_directory(directory)?;
    let file = profile_file_options()
        .create(true)
        .append(true)
        .open(path)?;
    if checked_profile_file_metadata(&file)?.len() > MAX_LOG_BYTES {
        file.set_len(0)?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(file)
}

pub(crate) fn event(message: &str) {
    let Some(file) = LOG_FILE.get() else {
        return;
    };
    let elapsed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    if let Ok(mut file) = file.lock() {
        let _ = writeln!(
            file,
            "{}.{} {}",
            elapsed.as_secs(),
            elapsed.subsec_millis(),
            message
        );
        let _ = file.flush();
    }
}

fn log_directory() -> PathBuf {
    #[cfg(target_os = "macos")]
    if let Some(home) = env::var_os("HOME") {
        return PathBuf::from(home).join("Library/Logs/Watra");
    }

    #[cfg(target_os = "windows")]
    if let Some(local_app_data) = env::var_os("LOCALAPPDATA") {
        return PathBuf::from(local_app_data).join("Watra/Logs");
    }

    #[cfg(target_os = "linux")]
    if let Some(state_home) = env::var_os("XDG_STATE_HOME") {
        return PathBuf::from(state_home).join("watra");
    }

    if let Some(home) = env::var_os("HOME") {
        #[cfg(target_os = "linux")]
        return PathBuf::from(home).join(".local/state/watra");

        #[cfg(not(target_os = "linux"))]
        return PathBuf::from(home).join(".watra/logs");
    }

    env::temp_dir().join("watra-logs")
}

#[cfg(all(test, unix))]
mod tests {
    use super::{MAX_LOG_BYTES, open_log_file};
    use std::{fs, os::unix::fs::PermissionsExt};
    use uuid::Uuid;

    #[test]
    fn diagnostic_log_is_private_on_creation_and_reopen() {
        let root = std::env::temp_dir().join(format!("watra-log-test-{}", Uuid::new_v4()));
        let path = root.join("watra.log");
        let file = open_log_file(&path).unwrap();
        assert_eq!(
            fs::metadata(&root).unwrap().permissions().mode() & 0o777,
            0o700
        );
        assert_eq!(file.metadata().unwrap().permissions().mode() & 0o777, 0o600);
        drop(file);
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        let file = open_log_file(&path).unwrap();
        assert_eq!(file.metadata().unwrap().permissions().mode() & 0o777, 0o600);
        drop(file);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn an_oversized_log_can_be_reopened() {
        let root = std::env::temp_dir().join(format!("watra-log-test-{}", Uuid::new_v4()));
        let path = root.join("watra.log");
        let file = open_log_file(&path).unwrap();
        file.set_len(MAX_LOG_BYTES + 1).unwrap();
        drop(file);

        let file = open_log_file(&path).unwrap();
        assert_eq!(file.metadata().unwrap().len(), 0);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_diagnostic_log_cannot_modify_a_linked_file() {
        let root = std::env::temp_dir().join(format!("watra-log-test-{}", Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        let other = root.join("unrelated");
        let path = root.join("watra.log");
        fs::write(&other, b"other file").unwrap();
        std::os::unix::fs::symlink(&other, &path).unwrap();
        assert!(open_log_file(&path).is_err());
        fs::remove_file(&path).unwrap();
        fs::hard_link(&other, &path).unwrap();
        assert!(open_log_file(&path).is_err());
        assert_eq!(fs::read(other).unwrap(), b"other file");
        fs::remove_dir_all(root).unwrap();
    }
}
