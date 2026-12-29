//! A site is a web origin. Cookies can additionally be shared across ports and subdomains.
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io,
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
    rc::Rc,
};
use url::Url;
use uuid::Uuid;

pub(crate) fn origin(address: &str) -> Option<String> {
    let url = Url::parse(address).ok()?;
    matches!(url.scheme(), "http" | "https").then(|| url.origin().ascii_serialization())
}

#[derive(Default)]
pub(crate) struct Site {
    pub(crate) cookies: usize,
    pub(crate) offline: bool,
}

pub(crate) type Sites = BTreeMap<String, Site>;

pub(crate) enum Request {
    Scan(Sites),
    Clear(String),
    Cache,
}

pub(crate) enum Outcome {
    Sites(Sites, bool),
    Cleared,
    Failed,
}

pub(crate) type Task = Box<dyn FnMut() -> Option<Outcome>>;

#[derive(Clone, Default)]
pub(crate) struct Overview {
    pub(crate) sites: Rc<Sites>,
    pub(crate) busy: bool,
    pub(crate) message: Option<&'static str>,
    pub(crate) scheduled: bool,
    pub(crate) persistent: bool,
}

// Hold the directory open until CEF has stopped. A different directory at the
// same path must never inherit an earlier confirmation.
pub(crate) struct ScheduledClear {
    space: String,
    directory: File,
}

impl ScheduledClear {
    pub(crate) fn new(root: &Path, space: &str) -> io::Result<Self> {
        Uuid::parse_str(space).map_err(io::Error::other)?;
        let directory = File::options()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
            .open(root.join(space))?;
        Ok(Self {
            space: space.to_owned(),
            directory,
        })
    }

    pub(crate) fn after_shutdown(self, root: &Path) -> io::Result<()> {
        let path = root.join(self.space);
        let expected = self.directory.metadata()?;
        let actual = fs::symlink_metadata(&path)?;
        if !fs::symlink_metadata(root)?.is_dir()
            || !actual.is_dir()
            || (actual.dev(), actual.ino()) != (expected.dev(), expected.ino())
        {
            return Err(io::Error::other("Space directory changed"));
        }
        fs::remove_dir_all(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn resets_only_the_confirmed_space_and_rejects_replacements() {
        let root = std::env::temp_dir().join(Uuid::new_v4().to_string());
        let id = Uuid::new_v4().to_string();
        let other = root.join(Uuid::new_v4().to_string());
        let path = root.join(&id);
        fs::create_dir_all(&other).unwrap();
        fs::write(other.join("keep"), b"account").unwrap();
        fs::create_dir(&path).unwrap();
        let clear = ScheduledClear::new(&root, &id).unwrap();
        fs::rename(&path, root.join("old")).unwrap();
        symlink(&other, &path).unwrap();
        assert!(clear.after_shutdown(&root).is_err());
        assert!(ScheduledClear::new(&root, &id).is_err());
        assert!(ScheduledClear::new(&root, "../other").is_err());
        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();
        symlink(&other, path.join("link")).unwrap();
        ScheduledClear::new(&root, &id)
            .unwrap()
            .after_shutdown(&root)
            .unwrap();
        assert!(!path.exists());
        assert_eq!(fs::read(other.join("keep")).unwrap(), b"account");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn only_web_origins_are_shown() {
        assert_eq!(
            origin("https://Example.org:8443/path?q=1").as_deref(),
            Some("https://example.org:8443")
        );
        assert!(origin("file:///private/tmp").is_none());
        assert!(origin("data:text/html,test").is_none());
    }
}
