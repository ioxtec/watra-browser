use crate::space_appearance::SpaceAppearance;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
};
use uuid::Uuid;

const FORMAT_VERSION: u32 = 1;
pub(crate) const MAX_TABS_PER_SPACE: usize = 100;
pub(crate) const MAX_RECENTLY_CLOSED_TABS: usize = 20;
pub(crate) const MIN_SIDEBAR_WIDTH: u16 = 180;
pub(crate) const MAX_SIDEBAR_WIDTH: u16 = 360;

fn default_sidebar_open() -> bool {
    true
}

fn default_sidebar_width() -> u16 {
    240
}

/// Durable browser metadata. Live engine sessions never enter this file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SavedSession {
    pub(crate) version: u32,
    pub(crate) profile_id: String,
    #[serde(default = "default_sidebar_open")]
    pub(crate) sidebar_open: bool,
    #[serde(default = "default_sidebar_width")]
    pub(crate) sidebar_width: u16,
    pub(crate) active_space_id: String,
    pub(crate) spaces: Vec<SavedSpace>,
    pub(crate) next_tab_id: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SavedSpace {
    pub(crate) id: String,
    pub(crate) name: String,
    #[serde(default)]
    pub(crate) appearance: SpaceAppearance,
    pub(crate) active_tab_id: u64,
    pub(crate) tabs: Vec<SavedTab>,
    #[serde(default)]
    pub(crate) recently_closed: Vec<SavedClosedTab>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SavedClosedTab {
    pub(crate) id: String,
    pub(crate) title: String,
    pub(crate) url: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SavedTab {
    pub(crate) id: String,
    pub(crate) runtime_id: u64,
    pub(crate) title: String,
    pub(crate) url: Option<String>,
    #[serde(default)]
    pub(crate) pinned_url: Option<String>,
}

impl SavedSession {
    pub(crate) fn fresh() -> Self {
        let space_id = Uuid::new_v4().to_string();
        Self {
            version: FORMAT_VERSION,
            profile_id: Uuid::new_v4().to_string(),
            sidebar_open: true,
            sidebar_width: default_sidebar_width(),
            active_space_id: space_id.clone(),
            spaces: vec![SavedSpace {
                id: space_id,
                name: "Default".into(),
                appearance: SpaceAppearance::default(),
                active_tab_id: 1,
                tabs: vec![SavedTab {
                    id: Uuid::new_v4().to_string(),
                    runtime_id: 1,
                    title: "New Tab".into(),
                    url: None,
                    pinned_url: None,
                }],
                recently_closed: Vec::new(),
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
                self.spaces.iter().all(|space| {
                    Uuid::parse_str(&space.id).is_ok()
                        && space_ids.insert(&space.id)
                        && !space.name.trim().is_empty()
                        && space.name.chars().count() <= 80
                        && !space.tabs.is_empty()
                        && space.tabs.len() <= MAX_TABS_PER_SPACE
                        && space.recently_closed.len() <= MAX_RECENTLY_CLOSED_TABS
                        && space
                            .tabs
                            .iter()
                            .any(|tab| tab.runtime_id == space.active_tab_id)
                        && space.tabs.iter().all(|tab| {
                            Uuid::parse_str(&tab.id).is_ok()
                                && tab.runtime_id < self.next_tab_id
                                && runtime_ids.insert(tab.runtime_id)
                                && stable_ids.insert(&tab.id)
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
                        && space.recently_closed.iter().all(|tab| {
                            Uuid::parse_str(&tab.id).is_ok()
                                && stable_ids.insert(&tab.id)
                                && tab.url.len() <= 8192
                                && url::Url::parse(&tab.url)
                                    .is_ok_and(|parsed| matches!(parsed.scheme(), "http" | "https"))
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
}

impl SessionStore {
    pub(crate) fn open() -> io::Result<(Self, SavedSession)> {
        Self::open_at(data_root()?)
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn open_development() -> io::Result<(Self, SavedSession)> {
        // Mock keychain encryption must never share a profile with real Keychain data.
        Self::open_at(data_root()?.join("Development"))
    }

    fn open_at(root: PathBuf) -> io::Result<(Self, SavedSession)> {
        private_directory(&root)?;
        let mut snapshots = snapshot_files(&root)?;
        snapshots.sort_by_key(|(generation, _)| *generation);
        let generation = snapshots.last().map_or(0, |(generation, _)| *generation);
        for (_, path) in snapshots.iter().rev() {
            if let Ok(bytes) = fs::read(path)
                && let Ok(saved) = serde_json::from_slice::<SavedSession>(&bytes)
                && saved.validate().is_ok()
            {
                return Ok((Self { root, generation }, saved));
            }
        }
        if !snapshots.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "no valid Watra session snapshot; existing files were preserved",
            ));
        }
        Ok((Self { root, generation }, SavedSession::fresh()))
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

    pub(crate) fn save(&mut self, session: &SavedSession) -> io::Result<()> {
        session.validate()?;
        let generation = self.generation + 1;
        let final_path = self.root.join(format!("session-{generation:020}.json"));
        let temporary_path = self
            .root
            .join(format!("session-{generation:020}-{}.tmp", Uuid::new_v4()));
        let bytes = serde_json::to_vec_pretty(session)?;
        let result = (|| {
            let mut file = private_file(&temporary_path)?;
            file.write_all(&bytes)?;
            file.sync_all()?;
            fs::rename(&temporary_path, &final_path)?;
            // Unix requires syncing the parent directory after a rename for durability.
            #[cfg(unix)]
            File::open(&self.root)?.sync_all()?;
            Ok::<(), io::Error>(())
        })();
        if result.is_err() {
            let _ = fs::remove_file(&temporary_path);
            return result;
        }
        self.generation = generation;
        let mut valid_snapshots = snapshot_files(&self.root)?
            .into_iter()
            .filter(|(_, path)| {
                fs::read(path)
                    .ok()
                    .and_then(|bytes| serde_json::from_slice::<SavedSession>(&bytes).ok())
                    .is_some_and(|saved| saved.validate().is_ok())
            })
            .collect::<Vec<_>>();
        valid_snapshots.sort_by_key(|(number, _)| *number);
        let old_count = valid_snapshots.len().saturating_sub(2);
        for (_, old_path) in valid_snapshots.into_iter().take(old_count) {
            let _ = fs::remove_file(old_path);
        }
        Ok(())
    }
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

fn private_directory(path: &Path) -> io::Result<()> {
    fs::create_dir_all(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

fn private_file(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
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
    fn old_sessions_default_sidebar_layout_and_new_layout_round_trips() {
        let mut session = SavedSession::fresh();
        let mut legacy = serde_json::to_value(&session).unwrap();
        legacy.as_object_mut().unwrap().remove("sidebar_open");
        legacy.as_object_mut().unwrap().remove("sidebar_width");
        let restored: SavedSession = serde_json::from_value(legacy).unwrap();
        assert!(restored.sidebar_open);
        assert_eq!(restored.sidebar_width, 240);

        session.sidebar_open = false;
        session.sidebar_width = 325;
        let restored: SavedSession =
            serde_json::from_str(&serde_json::to_string(&session).unwrap()).unwrap();
        assert!(!restored.sidebar_open);
        assert_eq!(restored.sidebar_width, 325);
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
    }

    #[test]
    fn accepts_multiple_spaces_with_distinct_tabs() {
        let mut session = SavedSession::fresh();
        let second = SavedSpace {
            id: Uuid::new_v4().to_string(),
            name: "Work".into(),
            appearance: SpaceAppearance::default(),
            active_tab_id: 2,
            tabs: vec![SavedTab {
                id: Uuid::new_v4().to_string(),
                runtime_id: 2,
                title: "New Tab".into(),
                url: None,
                pinned_url: None,
            }],
            recently_closed: Vec::new(),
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
        private_directory(&root).unwrap();
        let mut store = SessionStore {
            root: root.clone(),
            generation: 0,
        };
        let session = SavedSession::fresh();
        for _ in 0..3 {
            store.save(&session).unwrap();
        }
        assert_eq!(snapshot_files(&root).unwrap().len(), 2);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn restores_the_previous_snapshot_when_the_latest_is_corrupt() {
        let root = std::env::temp_dir().join(format!("watra-session-test-{}", Uuid::new_v4()));
        let (mut store, mut session) = SessionStore::open_at(root.clone()).unwrap();
        store.save(&session).unwrap();
        session.spaces[0].tabs[0].title = "Restored".into();
        store.save(&session).unwrap();
        fs::write(root.join("session-00000000000000000002.json"), b"invalid").unwrap();

        let (_, restored) = SessionStore::open_at(root.clone()).unwrap();
        assert_eq!(restored.spaces[0].tabs[0].title, "New Tab");
        fs::remove_dir_all(root).unwrap();
    }
}
