use super::BrowserShell;
use crate::{
    session_store::{MAX_TABS_PER_SPACE, SavedSpace, SavedTabGroup, valid_space_name},
    space_appearance::SpaceTheme,
};
use uuid::Uuid;

#[derive(Clone)]
pub(super) enum GroupChange {
    Create { tab: u64, name: String },
    Assign { tab: u64, group: Option<String> },
    Rename(String, String),
    SetTheme(String, SpaceTheme),
    ToggleCollapsed(String),
    TogglePinned(String),
    Dissolve(String),
}

impl GroupChange {
    fn apply(self, space: &mut SavedSpace) -> bool {
        match self {
            Self::Create { tab, name } => {
                if space.tab_groups.len() >= MAX_TABS_PER_SPACE {
                    return false;
                }
                let Some(tab) = space.tabs.iter_mut().find(|item| item.runtime_id == tab) else {
                    return false;
                };
                let group = SavedTabGroup {
                    id: Uuid::new_v4().to_string(),
                    name,
                    theme: space.appearance.theme,
                    collapsed: false,
                    pinned: false,
                };
                tab.group_id = Some(group.id.clone());
                space.tab_groups.push(group);
            }
            Self::Assign { tab, group } => {
                let Some(tab) = space.tabs.iter_mut().find(|item| item.runtime_id == tab) else {
                    return false;
                };
                if let Some(id) = &group {
                    let Some(group) = space.tab_groups.iter_mut().find(|group| &group.id == id)
                    else {
                        return false;
                    };
                    group.collapsed = false;
                }
                tab.group_id = group;
            }
            Self::Dissolve(id) => {
                let Some(index) = space.tab_groups.iter().position(|group| group.id == id) else {
                    return false;
                };
                space.tab_groups.remove(index);
                let memberships = space.tabs.iter_mut().map(|tab| &mut tab.group_id).chain(
                    space
                        .recently_closed
                        .iter_mut()
                        .chain(&mut space.archived_tabs)
                        .map(|tab| &mut tab.group_id),
                );
                for group_id in memberships {
                    if group_id.as_ref() == Some(&id) {
                        *group_id = None;
                    }
                }
            }
            Self::Rename(id, name) => return edit_group(space, id, |group| group.name = name),
            Self::SetTheme(id, theme) => return edit_group(space, id, |group| group.theme = theme),
            Self::ToggleCollapsed(id) => {
                return edit_group(space, id, |group| group.collapsed = !group.collapsed);
            }
            Self::TogglePinned(id) => {
                return edit_group(space, id, |group| group.pinned = !group.pinned);
            }
        }
        true
    }
}

fn edit_group(space: &mut SavedSpace, id: String, edit: impl FnOnce(&mut SavedTabGroup)) -> bool {
    let Some(group) = space.tab_groups.iter_mut().find(|group| group.id == id) else {
        return false;
    };
    edit(group);
    true
}

impl BrowserShell {
    pub(super) fn change_tab_group(&mut self, space_id: &str, change: GroupChange) {
        if self.space_id != space_id {
            return;
        }
        if let GroupChange::Create { name, .. } | GroupChange::Rename(_, name) = &change
            && (!valid_space_name(name) || name.chars().any(char::is_control))
        {
            self.session_save_error = Some("tab-group-name-invalid");
            return;
        }

        // Publish the edited metadata only after the current Space snapshot is durable.
        let mut session = self.saved_session();
        let space = session.active_space_mut();
        if !change.apply(space) {
            return;
        }
        let groups = space.tab_groups.clone();
        let memberships: Vec<_> = space.tabs.iter().map(|tab| tab.group_id.clone()).collect();
        let recently_closed = space.recently_closed.clone();
        let archived_tabs = space.archived_tabs.clone();
        if let Some(store) = &self.session_store
            && let Err(error) = store.write_now(|store| store.save(session))
        {
            self.session_save_error = Some("tab-group-save-failed");
            crate::diagnostics::event(&format!("tab.group.save_failed={error}"));
            return;
        }
        self.session_save_error = None;
        self.tab_groups = groups;
        self.recently_closed = recently_closed;
        self.archived_tabs = archived_tabs;
        for (tab, group) in self.tabs.iter_mut().zip(memberships) {
            tab.group_id = group;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session_store::{SavedClosedTab, SavedSession};

    #[test]
    fn only_a_local_group_can_receive_a_tab_and_dissolving_preserves_the_tab() {
        let session = SavedSession::fresh();
        let mut source = session.active_space().clone();
        let mut other = SavedSession::fresh().active_space().clone();
        assert!(
            GroupChange::Create {
                tab: 1,
                name: "Research".into(),
            }
            .apply(&mut source)
        );
        let id = source.tab_groups[0].id.clone();
        assert_eq!(source.tabs[0].group_id.as_deref(), Some(id.as_str()));
        assert!(
            !GroupChange::Assign {
                tab: 1,
                group: Some(id.clone())
            }
            .apply(&mut other)
        );
        assert_eq!(other.tabs[0].group_id, None);
        assert!(GroupChange::ToggleCollapsed(id.clone()).apply(&mut source));
        assert!(
            GroupChange::Assign {
                tab: 1,
                group: Some(id.clone())
            }
            .apply(&mut source)
        );
        assert!(!source.tab_groups[0].collapsed);
        source.recently_closed.push(SavedClosedTab {
            id: Uuid::new_v4().to_string(),
            title: "Closed page".into(),
            url: "https://example.test/closed".into(),
            group_id: Some(id.clone()),
        });
        source.archived_tabs.push(SavedClosedTab {
            id: Uuid::new_v4().to_string(),
            title: "Archived page".into(),
            url: "https://example.test/archived".into(),
            group_id: Some(id.clone()),
        });
        assert!(GroupChange::Dissolve(id).apply(&mut source));
        assert!(source.tab_groups.is_empty());
        assert_eq!(source.tabs[0].id, session.active_space().tabs[0].id);
        assert_eq!(source.tabs[0].group_id, None);
        assert_eq!(source.recently_closed[0].group_id, None);
        assert_eq!(source.archived_tabs[0].group_id, None);
    }
}
