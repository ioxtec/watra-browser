use crate::content_blocking::SiteExceptions;
use crate::split_view::SplitView;
use crate::{address_layout::ToolbarLayout, space_appearance::SpaceAppearance};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashSet, VecDeque},
    fs::{self, File, OpenOptions, TryLockError},
    io::{self, Read, Write},
    num::NonZeroU32,
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
};
use uuid::Uuid;

const FORMAT_VERSION: u32 = 1;
const MAX_CACHED_SNAPSHOT_BYTES: usize = 1024 * 1024;
pub(crate) const MAX_TABS_PER_SPACE: usize = 100;
pub(crate) const MAX_RECENTLY_CLOSED_TABS: usize = 20;
pub(crate) const MAX_ARCHIVED_TABS: usize = 100;
pub(crate) const MIN_SIDEBAR_WIDTH: u16 = 180;
pub(crate) const MAX_SIDEBAR_WIDTH: u16 = 360;

pub(crate) fn valid_space_name(name: &str) -> bool {
    !name.trim().is_empty() && name.chars().count() <= 80
}

fn default_sidebar_open() -> bool {
    true
}

pub(crate) fn default_sidebar_width() -> u16 {
    240
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct WindowFrame {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SavedTabWindow {
    pub tab_id: u64,
    pub frame: WindowFrame,
}

/// Durable browser metadata. Live engine sessions never enter this file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SavedSession {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) main_frame: Option<WindowFrame>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) tab_window: Option<SavedTabWindow>,
    pub(crate) version: u32,
    pub(crate) profile_id: String,
    #[serde(default = "default_sidebar_open")]
    pub(crate) sidebar_open: bool,
    #[serde(default = "default_sidebar_width")]
    pub(crate) sidebar_width: u16,
    #[serde(default)]
    pub(crate) new_tabs_first: bool,
    #[serde(default)]
    pub(crate) tab_suspension: bool,
    #[serde(default)]
    pub(crate) top_tabs: bool,
    #[serde(default)]
    pub(crate) automatic_picture_in_picture: bool,
    #[serde(default = "default_translucent_chrome")]
    pub(crate) translucent_chrome: bool,
    #[serde(default)]
    pub(crate) search_engine: crate::address_input::SearchEngine,
    #[serde(default)]
    pub(crate) color_scheme: crate::chrome_theme::ColorScheme,
    #[serde(default)]
    pub(crate) page_darkening: crate::page_darkening::PageDarkening,
    #[serde(default)]
    pub(crate) translucent_menus: bool,
    #[serde(default)]
    pub(crate) roomy_tabs: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) large_tab_labels: Option<bool>,
    #[serde(default, rename = "toolbar_visibility")]
    pub(crate) toolbar_layout: ToolbarLayout,
    pub(crate) active_space_id: String,
    pub(crate) spaces: Vec<SavedSpace>,
    pub(crate) next_tab_id: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SavedSpace {
    #[serde(default, skip_serializing_if = "SiteExceptions::is_empty")]
    pub(crate) ad_block_exceptions: SiteExceptions,
    pub(crate) id: String,
    pub(crate) name: String,
    #[serde(default)]
    pub(crate) appearance: SpaceAppearance,
    pub(crate) active_tab_id: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) split_view: Option<SplitView>,
    pub(crate) tabs: Vec<SavedTab>,
    #[serde(default)]
    pub(crate) recently_closed: Vec<SavedClosedTab>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) archived_tabs: Vec<SavedClosedTab>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) tab_groups: Vec<SavedTabGroup>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SavedTabGroup {
    pub(crate) id: String,
    pub(crate) name: String,
    #[serde(default)]
    pub(crate) theme: crate::space_appearance::SpaceTheme,
    #[serde(default)]
    pub(crate) collapsed: bool,
    #[serde(default)]
    pub(crate) pinned: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SavedClosedTab {
    pub(crate) id: String,
    pub(crate) title: String,
    pub(crate) url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) group_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SavedTab {
    pub(crate) id: String,
    pub(crate) runtime_id: u64,
    pub(crate) title: String,
    pub(crate) url: Option<String>,
    #[serde(default)]
    pub(crate) pinned_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) group_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) scroll_position: Option<ScrollPosition>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) pdf_page: Option<NonZeroU32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ScrollPosition {
    pub(crate) x: i32,
    pub(crate) y: i32,
}

pub(crate) const DEFAULT_TRANSLUCENT_CHROME: bool = true;

fn default_translucent_chrome() -> bool {
    DEFAULT_TRANSLUCENT_CHROME
}

// Persistent Space IDs must be UUIDs. Runtime-only IDs cannot be restored
// from a snapshot or used to allocate a persistent CEF directory.
pub(crate) fn private_space_id() -> String {
    format!("private-{}", Uuid::new_v4())
}

pub(crate) fn is_private_space(id: &str) -> bool {
    id.starts_with("private-")
}

impl SavedSession {
    pub(crate) fn valid_tab_window(&self) -> Option<SavedTabWindow> {
        let space = self
            .spaces
            .iter()
            .find(|s| s.id == self.active_space_id && !is_private_space(&s.id))?;
        self.tab_window.filter(|window| {
            window.tab_id != space.active_tab_id
                && space.tabs.iter().any(|tab| tab.runtime_id == window.tab_id)
                && !space
                    .split_view
                    .is_some_and(|split| split.other(window.tab_id).is_some())
        })
    }

    pub(crate) fn large_tab_labels(&self) -> bool {
        // Older profiles used the same preference for spacing and label size.
        self.large_tab_labels.unwrap_or(self.roomy_tabs)
    }

    pub(crate) fn fresh() -> Self {
        let space_id = Uuid::new_v4().to_string();
        Self {
            main_frame: None,
            tab_window: None,
            version: FORMAT_VERSION,
            profile_id: Uuid::new_v4().to_string(),
            sidebar_open: true,
            sidebar_width: default_sidebar_width(),
            new_tabs_first: false,
            tab_suspension: false,
            top_tabs: false,
            automatic_picture_in_picture: false,
            translucent_chrome: DEFAULT_TRANSLUCENT_CHROME,
            search_engine: Default::default(),
            color_scheme: Default::default(),
            page_darkening: Default::default(),
            translucent_menus: false,
            roomy_tabs: false,
            large_tab_labels: None,
            toolbar_layout: ToolbarLayout::preferred(),
            active_space_id: space_id.clone(),
            spaces: vec![SavedSpace {
                id: space_id,
                name: "Default".into(),
                appearance: SpaceAppearance::default(),
                ad_block_exceptions: Default::default(),
                active_tab_id: 1,
                split_view: None,
                tabs: vec![SavedTab {
                    id: Uuid::new_v4().to_string(),
                    runtime_id: 1,
                    title: "New Tab".into(),
                    url: None,
                    pinned_url: None,
                    group_id: None,
                    scroll_position: None,
                    pdf_page: None,
                }],
                recently_closed: Vec::new(),
                tab_groups: Vec::new(),
                archived_tabs: Vec::new(),
            }],
            next_tab_id: 2,
        }
    }

    pub(crate) fn active_space(&self) -> &SavedSpace {
        self.spaces
            .iter()
            .find(|space| space.id == self.active_space_id)
            .expect("saved session was validated")
    }

    pub(crate) fn active_space_mut(&mut self) -> &mut SavedSpace {
        self.spaces
            .iter_mut()
            .find(|space| space.id == self.active_space_id)
            .expect("saved session has an active Space")
    }

    fn validate(&self) -> io::Result<()> {
        let active_space = self
            .spaces
            .iter()
            .find(|space| space.id == self.active_space_id);
        let valid = self.version == FORMAT_VERSION
            && Uuid::parse_str(&self.profile_id).is_ok()
            && (1..=20).contains(&self.spaces.len())
            && active_space.is_some()
            && {
                let mut space_ids = HashSet::new();
                let mut runtime_ids = HashSet::new();
                let mut stable_ids = HashSet::new();
                let mut group_ids = HashSet::new();
                self.spaces.iter().all(|space| {
                    let local_groups: HashSet<_> = space
                        .tab_groups
                        .iter()
                        .map(|group| group.id.as_str())
                        .collect();
                    Uuid::parse_str(&space.id).is_ok_and(|id| space_ids.insert(id))
                        && valid_space_name(&space.name)
                        && !space.tabs.is_empty()
                        && space.tabs.len() <= MAX_TABS_PER_SPACE
                        && space.recently_closed.len() <= MAX_RECENTLY_CLOSED_TABS
                        && space.tab_groups.len() <= MAX_TABS_PER_SPACE
                        && space.tab_groups.iter().all(|group| {
                            valid_space_name(&group.name)
                                && Uuid::parse_str(&group.id).is_ok_and(|id| group_ids.insert(id))
                        })
                        && space.archived_tabs.len() <= MAX_ARCHIVED_TABS
                        && space
                            .tabs
                            .iter()
                            .any(|tab| tab.runtime_id == space.active_tab_id)
                        && space.split_view.is_none_or(|split| {
                            split.valid(space.active_tab_id, |id| {
                                space.tabs.iter().any(|tab| tab.runtime_id == id)
                            })
                        })
                        && space.tabs.iter().all(|tab| {
                            Uuid::parse_str(&tab.id).is_ok_and(|id| stable_ids.insert(id))
                                && tab.runtime_id < self.next_tab_id
                                && runtime_ids.insert(tab.runtime_id)
                                && tab
                                    .group_id
                                    .as_deref()
                                    .is_none_or(|id| local_groups.contains(id))
                                && tab.url.as_deref().is_none_or(|url| {
                                    url::Url::parse(url).is_ok_and(|parsed| {
                                        matches!(parsed.scheme(), "http" | "https")
                                    })
                                })
                                && tab.pinned_url.as_deref().is_none_or(|url| {
                                    url::Url::parse(url).is_ok_and(|parsed| {
                                        matches!(parsed.scheme(), "http" | "https")
                                    })
                                })
                        })
                        && space
                            .recently_closed
                            .iter()
                            .chain(&space.archived_tabs)
                            .all(|tab| {
                                Uuid::parse_str(&tab.id).is_ok_and(|id| stable_ids.insert(id))
                                    && tab
                                        .group_id
                                        .as_deref()
                                        .is_none_or(|id| local_groups.contains(id))
                                    && tab.url.len() <= 8192
                                    && url::Url::parse(&tab.url).is_ok_and(|parsed| {
                                        matches!(parsed.scheme(), "http" | "https")
                                    })
                            })
                })
            };
        if valid {
            Ok(())
        } else {
            Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "unsupported or invalid browser session",
            ))
        }
    }
}

/// Keeps two complete snapshots so a partial write cannot destroy the last session.
pub(crate) struct SessionStore {
    root: PathBuf,
    generation: u64,
    reserved_generations: HashSet<u64>,
    last_saved: Option<SavedSession>,
    recent_writes: VecDeque<(PathBuf, Vec<u8>)>,
    _lock: File,
}

/// Serializes background autosaves with immediate changes made by browser actions.
pub(crate) struct SessionPersistence {
    store: Mutex<SessionStore>,
    revision: AtomicU64,
}

impl SessionPersistence {
    pub(crate) fn new(store: SessionStore) -> Self {
        Self {
            store: Mutex::new(store),
            revision: AtomicU64::new(0),
        }
    }

    pub(crate) fn revision(&self) -> u64 {
        self.revision.load(Ordering::Acquire)
    }

    pub(crate) fn write_now(
        &self,
        write: impl FnOnce(&mut SessionStore) -> io::Result<()>,
    ) -> io::Result<()> {
        let mut store = self.store.lock().expect("session store lock poisoned");
        let result = write(&mut store);
        self.revision.fetch_add(1, Ordering::Release);
        result
    }

    pub(crate) fn checkpoint(&self, revision: u64, session: SavedSession) -> io::Result<()> {
        let mut store = self.store.lock().expect("session store lock poisoned");
        // A snapshot captured before a foreground action must never undo that action.
        if self.revision() == revision {
            store.checkpoint(session)?;
        }
        Ok(())
    }
}

impl SessionStore {
    pub(crate) fn open() -> io::Result<(Self, SavedSession)> {
        Self::open_at(data_root()?)
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn open_development(
        data_directory: Option<&Path>,
    ) -> io::Result<(Self, SavedSession)> {
        // Mock keychain encryption must never share a profile with real Keychain data.
        Self::open_at(match data_directory {
            Some(directory) => directory.to_owned(),
            None => data_root()?.join("Development"),
        })
    }

    fn open_at(root: PathBuf) -> io::Result<(Self, SavedSession)> {
        private_directory(&root)?;
        // Keep the lock file in place so every process locks the same file.
        let lock = profile_file_options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(root.join("session.lock"))?;
        checked_profile_file_metadata(&lock)?;
        lock.try_lock().map_err(|error| match error {
            TryLockError::WouldBlock => {
                io::Error::new(io::ErrorKind::WouldBlock, "Watra profile is already open")
            }
            TryLockError::Error(error) => error,
        })?;
        let mut snapshots = snapshot_files(&root)?;
        snapshots.sort_by_key(|(generation, _)| *generation);
        let mut store = Self {
            root,
            generation: 0,
            reserved_generations: HashSet::new(),
            last_saved: None,
            recent_writes: VecDeque::new(),
            _lock: lock,
        };
        if let Some((index, saved)) = snapshots
            .iter()
            .enumerate()
            .rev()
            .find_map(|(index, (_, path))| read_snapshot(path).map(|saved| (index, saved)))
        {
            store.generation = snapshots[index].0;
            // Preserve invalid snapshots encountered during restore without advancing to their generation.
            store.reserved_generations = snapshots[index + 1..]
                .iter()
                .map(|(generation, _)| *generation)
                .collect();
            store.last_saved = Some(saved.clone());
            return Ok((store, saved));
        }
        if !snapshots.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "no valid Watra session snapshot; existing files were preserved",
            ));
        }
        // Persist the IDs before CEF can create storage for the profile or its first space.
        let session = SavedSession::fresh();
        store.save(session.clone())?;
        Ok((store, session))
    }

    pub(crate) fn profile_cache_path(&self, profile_id: &str) -> io::Result<PathBuf> {
        let profile = self.profile_directory(profile_id)?;
        let path = profile.join("cef");
        private_directory(&path)?;
        Ok(path)
    }

    /// Each space gets a CEF cache of its own, including cookies and site storage.
    pub(crate) fn space_cache_path(root: &Path, space_id: &str) -> io::Result<PathBuf> {
        if Uuid::parse_str(space_id).is_err() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid space id",
            ));
        }
        // CEF expects each persistent profile directly below root_cache_path.
        let path = root.join(space_id);
        private_directory(&path)?;
        Ok(path)
    }

    pub(crate) fn profile_directory(&self, profile_id: &str) -> io::Result<PathBuf> {
        if Uuid::parse_str(profile_id).is_err() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid profile id",
            ));
        }
        let profiles = self.root.join("profiles");
        private_directory(&profiles)?;
        let profile = profiles.join(profile_id);
        private_directory(&profile)?;
        Ok(profile)
    }

    pub(crate) fn save_new_space(
        &mut self,
        mut session: SavedSession,
        space: &SavedSpace,
        next_tab_id: u64,
    ) -> io::Result<()> {
        session.spaces.push(space.clone());
        session.next_tab_id = next_tab_id;
        self.save(session)
    }

    fn persistent_session(&self, mut session: SavedSession) -> io::Result<SavedSession> {
        session.spaces.retain(|space| !is_private_space(&space.id));
        if is_private_space(&session.active_space_id) {
            let previous = self.last_saved.as_ref().map(|s| &s.active_space_id);
            let active = session
                .spaces
                .iter()
                .find(|space| Some(&space.id) == previous)
                .or_else(|| session.spaces.first())
                .ok_or_else(|| io::Error::other("A regular Space is required"))?;
            session.active_space_id.clone_from(&active.id);
        }
        session.tab_window = session.valid_tab_window();
        Ok(session)
    }

    pub(crate) fn checkpoint(&mut self, session: SavedSession) -> io::Result<()> {
        let session = self.persistent_session(session)?;
        if self.last_saved.as_ref() == Some(&session) {
            return Ok(());
        }
        self.write_snapshot(session)
    }

    pub(crate) fn save(&mut self, session: SavedSession) -> io::Result<()> {
        self.write_snapshot(self.persistent_session(session)?)
    }

    fn write_snapshot(&mut self, session: SavedSession) -> io::Result<()> {
        session.validate()?;
        let mut generation = self.generation;
        loop {
            generation = generation
                .checked_add(1)
                .ok_or_else(|| io::Error::other("Watra session generation exhausted"))?;
            if !self.reserved_generations.contains(&generation) {
                break;
            }
        }
        let final_path = self.root.join(format!("session-{generation:020}.json"));
        let temporary_path = self
            .root
            .join(format!("session-{generation:020}-{}.tmp", Uuid::new_v4()));
        let bytes = serde_json::to_vec_pretty(&session)?;
        #[cfg(unix)]
        let directory = File::open(&self.root)?;
        let result = (|| {
            let mut file = profile_file_options()
                .write(true)
                .create_new(true)
                .open(&temporary_path)?;
            file.write_all(&bytes)?;
            file.sync_all()?;
            fs::rename(&temporary_path, &final_path)
        })();
        if result.is_err() {
            let _ = fs::remove_file(&temporary_path);
            return result;
        }
        #[cfg(unix)]
        if let Err(error) = directory.sync_all() {
            // Withdraw the unconfirmed snapshot. If that fails, the next checkpoint retries it.
            self.last_saved = None;
            let _ = fs::remove_file(&final_path).and_then(|()| directory.sync_all());
            return Err(error);
        }
        self.generation = generation;
        self.last_saved = Some(session);
        if let Ok(snapshots) = snapshot_files(&self.root) {
            let mut valid_snapshots = snapshots
                .into_iter()
                .filter(|(_, path)| path == &final_path || self.is_complete_snapshot(path))
                .collect::<Vec<_>>();
            valid_snapshots.sort_by_key(|(number, _)| *number);
            let old_count = valid_snapshots.len().saturating_sub(2);
            for (_, old_path) in valid_snapshots.into_iter().take(old_count) {
                let _ = fs::remove_file(old_path);
            }
        }
        if bytes.len() <= MAX_CACHED_SNAPSHOT_BYTES {
            self.recent_writes.push_back((final_path, bytes));
            if self.recent_writes.len() > 2 {
                self.recent_writes.pop_front();
            }
        }
        Ok(())
    }

    fn is_complete_snapshot(&self, path: &Path) -> bool {
        let Some(bytes) = read_snapshot_bytes(path) else {
            return false;
        };
        // Confirm that retained files still match the bytes we validated and synced.
        self.recent_writes
            .iter()
            .any(|(saved_path, saved_bytes)| saved_path == path && *saved_bytes == bytes)
            || parse_snapshot(&bytes).is_some()
    }
}

fn read_snapshot(path: &Path) -> Option<SavedSession> {
    parse_snapshot(&read_snapshot_bytes(path)?)
}

fn read_snapshot_bytes(path: &Path) -> Option<Vec<u8>> {
    // Ignore aliases and other entries that cannot be complete snapshots.
    #[cfg(not(unix))]
    if !fs::symlink_metadata(path).ok()?.is_file() {
        return None;
    }
    let mut file = profile_file_options().read(true).open(path).ok()?;
    checked_profile_file_metadata(&file).ok()?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

fn parse_snapshot(bytes: &[u8]) -> Option<SavedSession> {
    let session: SavedSession = serde_json::from_slice(bytes).ok()?;
    session.validate().ok()?;
    Some(session)
}

fn snapshot_files(root: &Path) -> io::Result<Vec<(u64, PathBuf)>> {
    let mut snapshots = Vec::new();
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if let Some(number) = name
            .strip_prefix("session-")
            .and_then(|part| part.strip_suffix(".json"))
            .filter(|part| part.len() == 20 && part.bytes().all(|byte| byte.is_ascii_digit()))
            .and_then(|part| part.parse::<u64>().ok())
        {
            snapshots.push((number, entry.path()));
        }
    }
    Ok(snapshots)
}

fn data_root() -> io::Result<PathBuf> {
    #[cfg(target_os = "macos")]
    let path = std::env::var_os("HOME").map(|home| {
        PathBuf::from(home)
            .join("Library")
            .join("Application Support")
            .join("Watra")
    });
    #[cfg(target_os = "windows")]
    let path = std::env::var_os("LOCALAPPDATA").map(|root| PathBuf::from(root).join("Watra"));
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let path = std::env::var_os("XDG_DATA_HOME")
        .map(|root| PathBuf::from(root).join("watra"))
        .or_else(|| {
            std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share/watra"))
        });
    path.ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "user data directory unavailable"))
}

pub(crate) fn private_directory(path: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(path)?;
    if !fs::symlink_metadata(path)?.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Watra storage path must be a directory",
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

pub(crate) fn profile_file_options() -> OpenOptions {
    #[allow(unused_mut)]
    let mut options = OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // Validate the opened file and avoid waiting on a named pipe.
        options
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    options
}

pub(crate) fn checked_profile_file_metadata(file: &File) -> io::Result<fs::Metadata> {
    let metadata = file.metadata()?;
    let regular_file = metadata.is_file();
    #[cfg(unix)]
    let regular_file = {
        use std::os::unix::fs::MetadataExt;
        regular_file && metadata.nlink() == 1
    };
    if regular_file {
        Ok(metadata)
    } else {
        Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Watra profile files must be independent regular files",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn space_caches_use_distinct_private_directories() {
        let root = std::env::temp_dir().join(format!("watra-space-cache-test-{}", Uuid::new_v4()));
        let first = Uuid::new_v4().to_string();
        let second = Uuid::new_v4().to_string();
        let first_path = SessionStore::space_cache_path(&root, &first).unwrap();
        let second_path = SessionStore::space_cache_path(&root, &second).unwrap();
        assert_ne!(first_path, second_path);
        assert_eq!(first_path.parent(), Some(root.as_path()));
        assert!(first_path.is_dir() && second_path.is_dir());
        assert!(SessionStore::space_cache_path(&root, "../other").is_err());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&first_path).unwrap().permissions().mode() & 0o777,
                0o700
            );
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_space_cache_cannot_be_an_alias_for_another_space() {
        let root = std::env::temp_dir().join(format!("watra-space-cache-test-{}", Uuid::new_v4()));
        let first = SessionStore::space_cache_path(&root, &Uuid::new_v4().to_string()).unwrap();
        let second = Uuid::new_v4().to_string();
        std::os::unix::fs::symlink(first, root.join(&second)).unwrap();
        assert!(SessionStore::space_cache_path(&root, &second).is_err());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn profile_directory_rejects_path_traversal() {
        let root = std::env::temp_dir().join(format!("watra-profile-test-{}", Uuid::new_v4()));
        let (store, session) = SessionStore::open_at(root.clone()).unwrap();
        let profile = store.profile_directory(&session.profile_id).unwrap();
        assert_eq!(profile.parent(), Some(root.join("profiles").as_path()));
        assert!(store.profile_directory("../other").is_err());
        fs::remove_dir_all(root).unwrap();
    }
    use crate::space_appearance::{SpaceIcon, SpaceTheme};

    #[test]
    fn a_fresh_session_has_stable_ids_and_one_blank_tab() {
        let session = SavedSession::fresh();
        session.validate().unwrap();
        assert_eq!(session.active_space().tabs.len(), 1);
        assert_eq!(session.active_space().tabs[0].url, None);
    }

    #[test]
    fn old_sessions_default_to_slate_and_new_appearance_round_trips() {
        let mut session = SavedSession::fresh();
        let mut legacy = serde_json::to_value(&session).unwrap();
        legacy["spaces"][0]
            .as_object_mut()
            .unwrap()
            .remove("appearance");
        let restored: SavedSession = serde_json::from_value(legacy).unwrap();
        assert_eq!(
            restored.active_space().appearance,
            SpaceAppearance::default()
        );

        session.spaces[0].appearance.icon = SpaceIcon::Moon;
        session.spaces[0].appearance.theme = SpaceTheme::Ocean;
        let restored: SavedSession =
            serde_json::from_str(&serde_json::to_string(&session).unwrap()).unwrap();
        assert_eq!(
            restored.active_space().appearance,
            session.active_space().appearance
        );
    }

    #[test]
    fn old_sessions_default_tab_layout_and_new_layout_round_trips() {
        let mut session = SavedSession::fresh();
        let mut legacy = serde_json::to_value(&session).unwrap();
        legacy.as_object_mut().unwrap().remove("sidebar_open");
        legacy.as_object_mut().unwrap().remove("sidebar_width");
        legacy.as_object_mut().unwrap().remove("new_tabs_first");
        legacy.as_object_mut().unwrap().remove("top_tabs");
        legacy
            .as_object_mut()
            .unwrap()
            .remove("automatic_picture_in_picture");
        legacy.as_object_mut().unwrap().remove("translucent_chrome");
        legacy.as_object_mut().unwrap().remove("translucent_menus");
        legacy.as_object_mut().unwrap().remove("roomy_tabs");
        legacy.as_object_mut().unwrap().remove("search_engine");
        legacy.as_object_mut().unwrap().remove("color_scheme");
        legacy.as_object_mut().unwrap().remove("page_darkening");
        legacy.as_object_mut().unwrap().remove("toolbar_visibility");
        let restored: SavedSession = serde_json::from_value(legacy).unwrap();
        assert!(restored.sidebar_open);
        assert_eq!(restored.sidebar_width, 240);
        assert!(!restored.new_tabs_first);
        assert!(!restored.top_tabs);
        assert!(!restored.automatic_picture_in_picture);
        assert!(restored.translucent_chrome);
        assert!(!restored.translucent_menus);
        assert!(!restored.roomy_tabs);
        assert!(!restored.large_tab_labels());
        assert_eq!(
            restored.color_scheme,
            crate::chrome_theme::ColorScheme::Dark
        );
        assert_eq!(restored.page_darkening, Default::default());
        assert_eq!(restored.toolbar_layout, ToolbarLayout::default());

        session.sidebar_open = false;
        session.sidebar_width = 325;
        session.new_tabs_first = true;
        session.top_tabs = true;
        session.automatic_picture_in_picture = true;
        session.translucent_chrome = false;
        session.translucent_menus = true;
        session.roomy_tabs = true;
        let legacy = serde_json::to_value(&session).unwrap();
        assert!(legacy.get("large_tab_labels").is_none());
        assert!(
            serde_json::from_value::<SavedSession>(legacy)
                .unwrap()
                .large_tab_labels()
        );
        session.large_tab_labels = Some(false);
        assert_eq!(
            restored.search_engine,
            crate::address_input::SearchEngine::Google
        );
        session.search_engine = crate::address_input::SearchEngine::DuckDuckGo;
        session.color_scheme = crate::chrome_theme::ColorScheme::Light;
        session.page_darkening.enabled = true;
        session
            .page_darkening
            .exceptions
            .insert("example.test".into());
        session.toolbar_layout.hide_navigation = true;
        session.toolbar_layout.hide_forward = true;
        session.toolbar_layout.navigation_on_right = true;
        session.toolbar_layout.address_alignment = crate::address_layout::AddressAlignment::Right;
        let restored: SavedSession =
            serde_json::from_str(&serde_json::to_string(&session).unwrap()).unwrap();
        assert!(!restored.sidebar_open);
        assert_eq!(restored.sidebar_width, 325);
        assert!(restored.new_tabs_first);
        assert!(restored.top_tabs);
        assert!(restored.automatic_picture_in_picture);
        assert!(!restored.translucent_chrome);
        assert!(restored.translucent_menus);
        assert!(restored.roomy_tabs);
        assert!(!restored.large_tab_labels());
        assert_eq!(
            restored.search_engine,
            crate::address_input::SearchEngine::DuckDuckGo
        );
        assert_eq!(
            restored.color_scheme,
            crate::chrome_theme::ColorScheme::Light
        );
        assert_eq!(restored.page_darkening, session.page_darkening);
        assert_eq!(restored.toolbar_layout, session.toolbar_layout);
    }

    #[test]
    fn older_toolbar_preferences_keep_their_visibility_and_center_the_address() {
        let mut legacy = serde_json::to_value(SavedSession::fresh()).unwrap();
        legacy["toolbar_visibility"] = serde_json::json!({
            "hide_navigation": true,
            "hide_terminal": true
        });
        let restored: SavedSession = serde_json::from_value(legacy).unwrap();
        assert_eq!(
            restored.toolbar_layout,
            ToolbarLayout {
                hide_navigation: true,
                hide_terminal: true,
                ..ToolbarLayout::default()
            }
        );
    }

    #[test]
    fn rejects_non_web_urls_before_restoring_a_browser() {
        let mut session = SavedSession::fresh();
        session.spaces[0].tabs[0].url = Some("file:///private/document".into());
        assert!(session.validate().is_err());
    }

    #[test]
    fn pinned_tabs_survive_restart_and_older_sessions_remain_unpinned() {
        let mut session = SavedSession::fresh();
        session.spaces[0].tabs[0].url = Some("https://example.com/current".into());
        let mut legacy = serde_json::to_value(&session).unwrap();
        legacy["spaces"][0]["tabs"][0]
            .as_object_mut()
            .unwrap()
            .remove("pinned_url");
        let restored: SavedSession = serde_json::from_value(legacy).unwrap();
        assert_eq!(restored.active_space().tabs[0].pinned_url, None);

        session.spaces[0].tabs[0].pinned_url = Some("https://example.com/start".into());
        let restored: SavedSession =
            serde_json::from_slice(&serde_json::to_vec(&session).unwrap()).unwrap();
        restored.validate().unwrap();
        assert_eq!(
            restored.active_space().tabs[0].pinned_url.as_deref(),
            Some("https://example.com/start")
        );
    }

    #[test]
    fn recently_closed_tabs_are_space_local_and_old_sessions_still_load() {
        let mut session = SavedSession::fresh();
        let mut legacy = serde_json::to_value(&session).unwrap();
        legacy["spaces"][0]
            .as_object_mut()
            .unwrap()
            .remove("recently_closed");
        let restored: SavedSession = serde_json::from_value(legacy).unwrap();
        restored.validate().unwrap();
        assert!(restored.active_space().recently_closed.is_empty());

        let mut second = session.spaces[0].clone();
        second.id = Uuid::new_v4().to_string();
        second.tabs[0].id = Uuid::new_v4().to_string();
        second.tabs[0].runtime_id = 2;
        second.active_tab_id = 2;
        second.recently_closed.push(SavedClosedTab {
            id: Uuid::new_v4().to_string(),
            title: "Work page".into(),
            url: "https://work.example/".into(),
            group_id: None,
        });
        session.next_tab_id = 3;
        session.spaces.push(second);
        let restored: SavedSession =
            serde_json::from_slice(&serde_json::to_vec(&session).unwrap()).unwrap();
        restored.validate().unwrap();
        assert!(restored.spaces[0].recently_closed.is_empty());
        assert_eq!(
            restored.spaces[1].recently_closed[0].url,
            "https://work.example/"
        );
        assert_eq!(restored.spaces[1].recently_closed[0].group_id, None);
    }

    #[test]
    fn tab_groups_round_trip_and_keep_members_in_their_space() {
        let mut session = SavedSession::fresh();
        let mut second = session.spaces[0].clone();
        second.id = Uuid::new_v4().to_string();
        second.active_tab_id = 2;
        second.tabs[0].id = Uuid::new_v4().to_string();
        second.tabs[0].runtime_id = 2;
        session.spaces.push(second);
        session.next_tab_id = 3;

        let legacy = serde_json::to_value(&session).unwrap();
        assert!(legacy["spaces"][0].get("tab_groups").is_none());
        assert!(legacy["spaces"][0]["tabs"][0].get("group_id").is_none());
        assert_eq!(
            serde_json::from_value::<SavedSession>(legacy).unwrap(),
            session
        );

        let group = SavedTabGroup {
            id: Uuid::new_v4().to_string(),
            name: "Research".into(),
            theme: SpaceTheme::Ocean,
            collapsed: true,
            pinned: true,
        };
        session.spaces[0].tab_groups.push(group.clone());
        session.spaces[0].tabs[0].group_id = Some(group.id.clone());
        let closed = SavedClosedTab {
            id: Uuid::new_v4().to_string(),
            title: "Closed page".into(),
            url: "https://example.test/closed".into(),
            group_id: Some(group.id.clone()),
        };
        session.spaces[0].recently_closed.push(closed);
        let bytes = serde_json::to_vec(&session).unwrap();
        assert_eq!(parse_snapshot(&bytes), Some(session.clone()));

        session.spaces[1].tabs[0].group_id = Some(group.id.clone());
        assert!(session.validate().is_err());
        session.spaces[1].tabs[0].group_id = None;
        let closed = session.spaces[0].recently_closed.pop().unwrap();
        session.spaces[1].recently_closed.push(closed);
        assert!(session.validate().is_err());
        session.spaces[1].recently_closed.clear();
        session.spaces[1].tab_groups.push(group);
        assert!(session.validate().is_err());
    }

    #[test]
    fn split_view_requires_distinct_tabs_in_its_own_space() {
        let mut session = SavedSession::fresh();
        let mut tab = session.spaces[0].tabs[0].clone();
        tab.id = Uuid::new_v4().to_string();
        tab.runtime_id = 2;
        session.next_tab_id = 3;
        session.spaces[0].tabs.push(tab);
        let legacy = serde_json::to_value(&session).unwrap();
        assert!(legacy["spaces"][0].get("split_view").is_none());
        assert_eq!(
            serde_json::from_value::<SavedSession>(legacy).unwrap(),
            session
        );
        session.spaces[0].split_view = Some(SplitView::new(1, 2));
        let snapshot = serde_json::to_vec(&session).unwrap();
        assert_eq!(parse_snapshot(&snapshot), Some(session.clone()));
        session.spaces[0].split_view = Some(SplitView::new(1, 1));
        assert!(session.validate().is_err());
        session.spaces[0].split_view = Some(SplitView::new(1, 2));
        let mut other = session.spaces[0].clone();
        other.id = Uuid::new_v4().to_string();
        other.active_tab_id = 2;
        other.tabs = vec![session.spaces[0].tabs.pop().unwrap()];
        other.split_view = None;
        session.spaces.push(other);
        assert!(session.validate().is_err());
        session.spaces[0].split_view = None;
        session.validate().unwrap();
    }

    #[test]
    fn archived_tabs_round_trip_only_in_their_source_space() {
        let mut session = SavedSession::fresh();
        let legacy = serde_json::to_value(&session).unwrap();
        assert!(legacy["spaces"][0].get("archived_tabs").is_none());
        let restored: SavedSession = serde_json::from_value(legacy).unwrap();
        assert!(restored.active_space().archived_tabs.is_empty());

        let mut second = SavedSession::fresh().spaces.remove(0);
        second.tabs[0].runtime_id = 2;
        second.active_tab_id = 2;
        let archived = SavedClosedTab {
            id: Uuid::new_v4().to_string(),
            title: "Work page".into(),
            url: "https://work.example/".into(),
            group_id: None,
        };
        second.archived_tabs.push(archived.clone());
        session.spaces.push(second);
        session.next_tab_id = 3;

        let mut restored: SavedSession =
            serde_json::from_slice(&serde_json::to_vec(&session).unwrap()).unwrap();
        restored.validate().unwrap();
        assert!(restored.spaces[0].archived_tabs.is_empty());
        assert_eq!(
            restored.spaces[1].archived_tabs,
            std::slice::from_ref(&archived)
        );
        restored.spaces[0].recently_closed.push(archived);
        assert!(restored.validate().is_err());
    }

    #[test]
    fn accepts_multiple_spaces_with_distinct_tabs() {
        let mut session = SavedSession::fresh();
        let second = SavedSpace {
            id: Uuid::new_v4().to_string(),
            name: "Work".into(),
            appearance: SpaceAppearance::default(),
            ad_block_exceptions: Default::default(),
            active_tab_id: 2,
            split_view: None,
            tabs: vec![SavedTab {
                id: Uuid::new_v4().to_string(),
                runtime_id: 2,
                title: "New Tab".into(),
                url: None,
                pinned_url: None,
                group_id: None,
                scroll_position: None,
                pdf_page: None,
            }],
            recently_closed: Vec::new(),
            tab_groups: Vec::new(),
            archived_tabs: Vec::new(),
        };
        session.spaces.push(second);
        session.next_tab_id = 3;
        session.validate().unwrap();
        session.active_space_id = session.spaces[1].id.clone();
        session.validate().unwrap();
        assert_eq!(session.active_space().name, "Work");
    }

    #[test]
    fn rejects_duplicate_runtime_tab_ids_across_spaces() {
        let mut session = SavedSession::fresh();
        let mut second = session.spaces[0].clone();
        second.id = Uuid::new_v4().to_string();
        second.tabs[0].id = Uuid::new_v4().to_string();
        session.spaces.push(second);
        assert!(session.validate().is_err());
    }

    fn add_second_space(session: &mut SavedSession) {
        let mut second = session.active_space().clone();
        second.id = Uuid::new_v4().to_string();
        second.tabs[0].id = Uuid::new_v4().to_string();
        second.tabs[0].runtime_id = 2;
        second.active_tab_id = 2;
        session.next_tab_id = 3;
        session.spaces.push(second);
    }

    #[test]
    fn rejects_equivalent_tab_ids_across_spaces_and_tab_states() {
        let mut session = SavedSession::fresh();
        add_second_space(&mut session);
        let id = Uuid::parse_str(&session.spaces[0].tabs[0].id).unwrap();
        let alias = id.simple().to_string();
        session.spaces[1].tabs[0].id = alias.clone();
        assert!(session.validate().is_err());

        session.spaces[1].tabs[0].id = Uuid::new_v4().simple().to_string();
        session.validate().unwrap();
        let closed = SavedClosedTab {
            id: alias,
            title: "Work".into(),
            url: "https://work.example/".into(),
            group_id: None,
        };
        session.spaces[1].recently_closed.push(closed.clone());
        assert!(session.validate().is_err());
        session.spaces[1].recently_closed.clear();
        session.spaces[1].archived_tabs.push(closed);
        assert!(session.validate().is_err());
    }

    #[test]
    fn rejects_different_spellings_of_the_same_space_id() {
        let mut session = SavedSession::fresh();
        session.spaces[0].id = "50f21e1d-f7b7-4452-b60f-c6b6d2f3dd22".into();
        session.active_space_id = session.spaces[0].id.clone();
        let mut second = session.spaces[0].clone();
        second.id = second.id.to_ascii_uppercase();
        second.tabs[0].id = Uuid::new_v4().to_string();
        second.tabs[0].runtime_id = 2;
        second.active_tab_id = 2;
        session.next_tab_id = 3;
        session.spaces.push(second);
        assert!(session.validate().is_err());
    }

    #[test]
    fn accepts_at_most_the_tab_count_that_the_shell_can_create() {
        let mut session = SavedSession::fresh();
        for runtime_id in 2..=MAX_TABS_PER_SPACE as u64 + 1 {
            session.spaces[0].tabs.push(SavedTab {
                id: Uuid::new_v4().to_string(),
                runtime_id,
                title: "New Tab".into(),
                url: None,
                pinned_url: None,
                group_id: None,
                scroll_position: None,
                pdf_page: None,
            });
            session.next_tab_id = runtime_id + 1;
            if session.spaces[0].tabs.len() == MAX_TABS_PER_SPACE {
                session.validate().unwrap();
            }
        }
        assert!(session.validate().is_err());
    }

    #[test]
    fn keeps_the_last_two_complete_snapshots() {
        let root = std::env::temp_dir().join(format!("watra-session-test-{}", Uuid::new_v4()));
        let (mut store, session) = SessionStore::open_at(root.clone()).unwrap();
        for _ in 0..3 {
            store.save(session.clone()).unwrap();
        }
        assert_eq!(snapshot_files(&root).unwrap().len(), 2);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn only_a_background_tab_from_the_active_regular_space_can_restore_a_window() {
        let mut session = SavedSession::fresh();
        let frame = WindowFrame {
            x: -900,
            y: 70,
            width: 860,
            height: 640,
        };
        let window = SavedTabWindow { tab_id: 2, frame };
        session.main_frame = Some(frame);
        session.tab_window = Some(window);
        assert!(session.valid_tab_window().is_none());
        let mut tab = session.spaces[0].tabs[0].clone();
        tab.runtime_id = 2;
        tab.id = Uuid::new_v4().to_string();
        session.spaces[0].tabs.push(tab);
        session.next_tab_id = 3;
        let mut restored: SavedSession =
            serde_json::from_slice(&serde_json::to_vec(&session).unwrap()).unwrap();
        restored.validate().unwrap();
        assert_eq!(restored.main_frame, Some(frame));
        assert_eq!(restored.valid_tab_window(), Some(window));
        restored.spaces[0].split_view = Some(SplitView::new(1, 2));
        assert!(restored.valid_tab_window().is_none());
        restored.spaces[0].split_view = None;
        restored.spaces[0].active_tab_id = 2;
        assert!(restored.valid_tab_window().is_none());
        restored.spaces[0].active_tab_id = 1;
        restored.active_space_id = private_space_id();
        restored.spaces[0].id = restored.active_space_id.clone();
        assert!(restored.valid_tab_window().is_none());
    }

    #[test]
    fn private_tabs_never_reach_explicit_saves_or_checkpoints() {
        let root = std::env::temp_dir().join(format!("watra-private-{}", Uuid::new_v4()));
        let (mut store, mut session) = SessionStore::open_at(root.clone()).unwrap();
        add_second_space(&mut session);
        session.active_space_id = session.spaces[1].id.clone();
        let regular = session.clone();
        store.save(regular.clone()).unwrap();
        let generation = store.generation;
        let mut private = session.active_space().clone();
        private.id = private_space_id();
        private.tabs[0].url = Some("https://private.example/hidden".into());
        session.active_space_id = private.id.clone();
        session.spaces.push(private);
        assert!(session.validate().is_err());
        store.checkpoint(session.clone()).unwrap();
        assert_eq!(store.generation, generation);
        store.save(session.clone()).unwrap();
        session.sidebar_open = !regular.sidebar_open;
        store.checkpoint(session).unwrap();
        drop(store);
        let (_, restored) = SessionStore::open_at(root.clone()).unwrap();
        assert_eq!(restored.active_space_id, regular.active_space_id);
        assert_eq!(restored.spaces, regular.spaces);
        for file in fs::read_dir(&root).unwrap().flatten() {
            if file.path().extension().is_some_and(|ext| ext == "json") {
                assert!(
                    !fs::read_to_string(file.path())
                        .unwrap()
                        .contains("private.example")
                );
            }
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_checkpoint_skips_the_session_already_saved_by_an_explicit_action() {
        let root = std::env::temp_dir().join(format!("watra-session-test-{}", Uuid::new_v4()));
        let (mut store, mut session) = SessionStore::open_at(root.clone()).unwrap();
        store.checkpoint(session.clone()).unwrap();
        assert_eq!(store.generation, 1);
        session.sidebar_open = false;
        store.save(session.clone()).unwrap();
        store.checkpoint(session.clone()).unwrap();
        assert_eq!(store.generation, 2);
        session.sidebar_open = true;
        store.checkpoint(session).unwrap();
        assert_eq!(store.generation, 3);
        drop(store);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_queued_checkpoint_cannot_undo_a_foreground_save() {
        let root = std::env::temp_dir().join(format!("watra-session-test-{}", Uuid::new_v4()));
        let (store, original) = SessionStore::open_at(root.clone()).unwrap();
        let persistence = SessionPersistence::new(store);
        let revision = persistence.revision();
        let mut queued = original.clone();
        queued.sidebar_width = MIN_SIDEBAR_WIDTH;
        let mut saved = original;
        saved.sidebar_open = false;
        persistence
            .write_now(|store| store.save(saved.clone()))
            .unwrap();
        persistence.checkpoint(revision, queued).unwrap();
        drop(persistence);

        let (store, restored) = SessionStore::open_at(root.clone()).unwrap();
        assert_eq!(restored, saved);
        drop(store);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_new_space_snapshot_survives_reopen_before_its_cache_exists() {
        let root = std::env::temp_dir().join(format!("watra-session-test-{}", Uuid::new_v4()));
        let (mut store, original) = SessionStore::open_at(root.clone()).unwrap();
        let mut space = SavedSession::fresh().spaces.remove(0);
        space.active_tab_id = original.next_tab_id;
        space.tabs[0].runtime_id = space.active_tab_id;
        let next_tab_id = original.next_tab_id + 1;

        let blocked_snapshot = root.join("session-00000000000000000002.json");
        fs::create_dir(&blocked_snapshot).unwrap();
        assert!(
            store
                .save_new_space(original.clone(), &space, next_tab_id)
                .is_err()
        );
        fs::remove_dir(&blocked_snapshot).unwrap();
        store
            .save_new_space(original.clone(), &space, next_tab_id)
            .unwrap();
        drop(store);

        assert!(!root.join("profiles").exists());
        let (store, restored) = SessionStore::open_at(root.clone()).unwrap();
        assert_eq!(restored.active_space_id, original.active_space_id);
        assert_eq!(restored.spaces, vec![original.spaces[0].clone(), space]);
        assert_eq!(restored.next_tab_id, next_tab_id);
        drop(store);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn restores_both_spaces_when_a_newer_snapshot_reuses_a_tab_id() {
        let root = std::env::temp_dir().join(format!("watra-session-test-{}", Uuid::new_v4()));
        let (mut store, mut original) = SessionStore::open_at(root.clone()).unwrap();
        add_second_space(&mut original);
        store.save(original.clone()).unwrap();
        drop(store);

        let mut invalid = original.clone();
        invalid.spaces[1].tabs[0].id = original.spaces[0].tabs[0].id.replace('-', "");
        let path = root.join("session-00000000000000000003.json");
        let bytes = serde_json::to_vec(&invalid).unwrap();
        fs::write(&path, &bytes).unwrap();
        let (mut store, restored) = SessionStore::open_at(root.clone()).unwrap();
        assert_eq!(restored, original);
        store.save(restored).unwrap();
        assert_eq!(fs::read(path).unwrap(), bytes);
        drop(store);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn restores_the_previous_snapshot_when_the_latest_is_corrupt() {
        let root = std::env::temp_dir().join(format!("watra-session-test-{}", Uuid::new_v4()));
        let (mut store, mut session) = SessionStore::open_at(root.clone()).unwrap();
        session.spaces[0].tabs[0].title = "Restored".into();
        store.save(session).unwrap();
        drop(store);
        fs::write(root.join("session-00000000000000000002.json"), b"invalid").unwrap();

        let (_, restored) = SessionStore::open_at(root.clone()).unwrap();
        assert_eq!(restored.spaces[0].tabs[0].title, "New Tab");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_corrupted_recent_write_cannot_displace_the_last_complete_backup() {
        let root = std::env::temp_dir().join(format!("watra-session-test-{}", Uuid::new_v4()));
        let (mut store, original) = SessionStore::open_at(root.clone()).unwrap();
        let mut session = original.clone();
        session.sidebar_open = false;
        store.save(session.clone()).unwrap();
        fs::write(root.join("session-00000000000000000002.json"), b"invalid").unwrap();
        session.sidebar_width = MIN_SIDEBAR_WIDTH;
        store.save(session).unwrap();
        drop(store);
        fs::write(root.join("session-00000000000000000003.json"), b"invalid").unwrap();

        let (store, restored) = SessionStore::open_at(root.clone()).unwrap();
        assert_eq!(restored, original);
        drop(store);
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_snapshot_alias_cannot_restore_another_profiles_session() {
        let root = std::env::temp_dir().join(format!("watra-session-test-{}", Uuid::new_v4()));
        let (store, original) = SessionStore::open_at(root.clone()).unwrap();
        drop(store);

        let alias = root.join("session-00000000000000000002.json");
        let blocked_slot = root.join("session-00000000000000000004.json");
        let hard_link = root.join("session-00000000000000000005.json");
        let distant_alias = root.join("session-18446744073709551615.json");
        let other_profile = root.join("unrelated.json");
        let other_session = serde_json::to_vec(&SavedSession::fresh()).unwrap();
        fs::write(&other_profile, &other_session).unwrap();
        std::os::unix::fs::symlink(&other_profile, &alias).unwrap();
        fs::hard_link(&other_profile, &hard_link).unwrap();
        std::os::unix::fs::symlink(&other_profile, &distant_alias).unwrap();
        fs::create_dir(&blocked_slot).unwrap();

        let (mut store, mut restored) = SessionStore::open_at(root.clone()).unwrap();
        assert_eq!(restored, original);
        restored.sidebar_open = false;
        store.checkpoint(restored.clone()).unwrap();
        assert_eq!(store.generation, 3);
        restored.sidebar_open = true;
        store.checkpoint(restored).unwrap();
        assert_eq!(store.generation, 6);
        assert!(fs::symlink_metadata(alias).unwrap().is_symlink());
        assert!(fs::symlink_metadata(distant_alias).unwrap().is_symlink());
        assert!(blocked_slot.is_dir());
        assert_eq!(fs::read(hard_link).unwrap(), other_session);
        assert_eq!(fs::read(other_profile).unwrap(), other_session);
        drop(store);
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_profile_lock_requires_a_file_owned_by_only_that_profile() {
        let root = std::env::temp_dir().join(format!("watra-session-test-{}", Uuid::new_v4()));
        let symbolic = root.join("symbolic");
        let hard = root.join("hard");
        fs::create_dir_all(&symbolic).unwrap();
        fs::create_dir_all(&hard).unwrap();
        let unrelated = root.join("unrelated");
        fs::write(&unrelated, b"other profile lock").unwrap();
        std::os::unix::fs::symlink(&unrelated, symbolic.join("session.lock")).unwrap();
        fs::hard_link(&unrelated, hard.join("session.lock")).unwrap();

        assert!(SessionStore::open_at(symbolic.clone()).is_err());
        assert!(SessionStore::open_at(hard.clone()).is_err());
        assert!(snapshot_files(&symbolic).unwrap().is_empty());
        assert!(snapshot_files(&hard).unwrap().is_empty());
        assert_eq!(fs::read(unrelated).unwrap(), b"other profile lock");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_profile_has_one_writer_and_keeps_its_ids_after_reopening() {
        let root = std::env::temp_dir().join(format!("watra-session-test-{}", Uuid::new_v4()));
        let (store, original) = SessionStore::open_at(root.clone()).unwrap();
        let error = SessionStore::open_at(root.clone()).err().unwrap();
        assert_eq!(error.kind(), io::ErrorKind::WouldBlock);

        let (development_store, development) =
            SessionStore::open_at(root.join("Development")).unwrap();
        assert_ne!(original.profile_id, development.profile_id);
        drop(development_store);
        drop(store);

        let (store, restored) = SessionStore::open_at(root.clone()).unwrap();
        assert_eq!(original, restored);
        assert_eq!(snapshot_files(&root).unwrap().len(), 1);
        drop(store);
        fs::remove_dir_all(root).unwrap();
    }
}
