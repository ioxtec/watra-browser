use super::{BrowserShell, chrome, tab_row};
use crate::browser_shell::BrowserTab;
use crate::{
    browser_shell::tab_groups::GroupChange, session_store::SavedTabGroup,
    space_appearance::SpaceTheme,
};
use gpui::{prelude::*, *};
use std::collections::HashMap;

mod menu;

pub(super) use menu::render as menu;
pub(in crate::browser_shell) use menu::{GroupMenu, open_menu};

pub(super) struct TabDrag {
    space_id: String,
    tab_id: u64,
    group_id: Option<String>,
    title: String,
}

struct DragLabel(String, crate::chrome_theme::ChromePalette);

impl Render for DragLabel {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .max_w(px(190.))
            .px_2()
            .py_1()
            .rounded_md()
            .bg(rgb(self.1.panel))
            .text_color(rgb(self.1.text))
            .text_sm()
            .overflow_hidden()
            .whitespace_nowrap()
            .text_ellipsis()
            .child(self.0.clone())
    }
}

pub(super) fn draggable_tab(
    row: Stateful<Div>,
    shell: &BrowserShell,
    tab: &super::super::BrowserTab,
) -> Stateful<Div> {
    let palette = shell.chrome();
    row.on_drag(
        TabDrag {
            space_id: shell.space_id.clone(),
            tab_id: tab.id,
            group_id: tab.group_id.clone(),
            title: tab.title.clone(),
        },
        move |drag, _, _, cx| cx.new(|_| DragLabel(drag.title.clone(), palette)),
    )
}

pub(in crate::browser_shell) enum TabListItem<'a> {
    Group(&'a SavedTabGroup, bool),
    Tab(&'a BrowserTab, Option<SpaceTheme>),
}

impl TabListItem<'_> {
    pub(in crate::browser_shell) fn represents(&self, tab_id: u64) -> bool {
        match self {
            Self::Group(group, active) => group.collapsed && *active,
            Self::Tab(tab, _) => tab.id == tab_id,
        }
    }
}

pub(in crate::browser_shell) fn visible_items<'a>(
    tabs: &'a [BrowserTab],
    groups: &'a [SavedTabGroup],
    active_tab: u64,
) -> Vec<TabListItem<'a>> {
    let mut members = HashMap::<&str, Vec<_>>::new();
    let mut ungrouped = Vec::new();
    for tab in tabs.iter().filter(|tab| tab.pinned_url.is_none()) {
        if let Some(id) = tab.group_id.as_deref() {
            members.entry(id).or_default().push(tab);
        } else {
            ungrouped.push(tab);
        }
    }

    let mut items = Vec::new();
    for pinned in [true, false] {
        for group in groups.iter().filter(|group| group.pinned == pinned) {
            let tabs = members.remove(group.id.as_str()).unwrap_or_default();
            let active = tabs.iter().any(|tab| tab.id == active_tab);
            items.push(TabListItem::Group(group, active));
            if !group.collapsed {
                items.extend(
                    tabs.into_iter()
                        .map(|tab| TabListItem::Tab(tab, Some(group.theme))),
                );
            }
        }
        if pinned {
            items.extend(ungrouped.drain(..).map(|tab| TabListItem::Tab(tab, None)));
        }
    }
    items
}

pub(super) fn rows(shell: &BrowserShell, cx: &mut Context<BrowserShell>) -> Vec<AnyElement> {
    visible_items(&shell.tabs, &shell.tab_groups, shell.active_tab)
        .into_iter()
        .map(|item| match item {
            TabListItem::Group(group, active) => {
                header(shell, group, active, None, cx).into_any_element()
            }
            TabListItem::Tab(tab, Some(theme)) => div()
                .ml(px(10.))
                .border_l_1()
                .border_color(chrome::tint(theme.accent(), 0.4))
                .child(tab_row(shell, tab, None, cx))
                .into_any_element(),
            TabListItem::Tab(tab, None) => tab_row(shell, tab, None, cx).into_any_element(),
        })
        .collect()
}

pub(in crate::browser_shell) fn header(
    shell: &BrowserShell,
    group: &SavedTabGroup,
    active: bool,
    width: Option<Pixels>,
    cx: &mut Context<BrowserShell>,
) -> impl IntoElement {
    let palette = shell.chrome();
    let space_id = shell.space_id.clone();
    let id = group.id.clone();
    let menu_id = id.clone();
    let target_id = id.clone();
    let target_space = space_id.clone();
    let highlight_id = id.clone();
    let highlight_space = space_id.clone();
    let highlight = chrome::tint(group.theme.accent(), 0.26);
    let accent = rgb(crate::space_appearance::SpaceAppearance {
        theme: group.theme,
        ..Default::default()
    }
    .accent_text_on(shell.chrome_background()));
    let label = shell.localization.text("tab-group-options");
    let row = div()
        .id(ElementId::Name(format!("tab-group-{id}").into()))
        .relative()
        .h(px(if shell.roomy_tabs && width.is_none() {
            36.
        } else {
            30.
        }))
        .when_some(width, |row, width| row.w(width))
        .flex_shrink_0()
        .px_2()
        .rounded_md()
        .flex()
        .gap_2()
        .items_center()
        .cursor_pointer()
        .hover(|style| style.bg(rgba(palette.hover)))
        .drag_over(move |style, drag: &TabDrag, _, _| {
            if drag.space_id == highlight_space && drag.group_id.as_ref() != Some(&highlight_id) {
                style.bg(highlight)
            } else {
                style
            }
        })
        .on_drop(cx.listener(move |shell, drag: &TabDrag, _, cx| {
            if drag.space_id == target_space && drag.group_id.as_ref() != Some(&target_id) {
                shell.tab_group_menu = None;
                shell.change_tab_group(
                    &target_space,
                    GroupChange::Assign {
                        tab: drag.tab_id,
                        group: Some(target_id.clone()),
                    },
                );
                cx.notify();
            }
        }))
        .when(active && group.collapsed, |row| {
            row.bg(chrome::tint(group.theme.accent(), 0.15))
        })
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |shell, _, _, cx| {
                shell.tab_group_menu = None;
                shell.change_tab_group(&space_id, GroupChange::ToggleCollapsed(id.clone()));
                cx.notify();
            }),
        )
        .child(
            div()
                .text_color(accent)
                .child(if group.collapsed { "▸" } else { "▾" }),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .text_sm()
                .when(shell.large_tab_labels, |label| label.text_size(px(16.)))
                .font_weight(FontWeight::MEDIUM)
                .text_color(accent)
                .child(group.name.clone()),
        )
        .when(group.pinned, |row| {
            row.child(chrome::icon(chrome::Icon::Pin, accent))
        })
        .child(
            div()
                .id("tab-group-options")
                .size(px(22.))
                .flex()
                .items_center()
                .justify_center()
                .rounded_md()
                .hover(|style| style.bg(rgba(palette.pressed)))
                .tooltip(move |_, cx| cx.new(|_| chrome::Tooltip(label.clone(), palette)).into())
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |shell, event: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        open_menu(
                            shell,
                            GroupMenu::Group(menu_id.clone()),
                            event.position,
                            window,
                            cx,
                        );
                    }),
                )
                .child(chrome::icon(chrome::Icon::Menu, rgb(palette.muted))),
        )
        .when(width.is_none() && active && group.collapsed, |row| {
            row.child(shell.tab_list_scroll.measure_active_tab(shell.active_tab))
        });
    crate::browser_shell::tab_hover::attach(
        row,
        shell,
        crate::browser_shell::tab_hover::Target::Group(group.id.clone()),
        cx,
    )
}

#[cfg(test)]
mod tests {
    use super::{BrowserTab, SavedTabGroup, SpaceTheme, TabListItem, visible_items};
    use crate::session_store::SavedSession;

    #[test]
    fn collapsed_group_represents_its_active_tab_and_pinned_tabs_stay_separate() {
        let session = SavedSession::fresh();
        let mut tab = session.active_space().tabs[0].clone();
        tab.group_id = Some("first".into());
        let member = BrowserTab::from(&tab);
        tab.runtime_id = 2;
        tab.group_id = Some("pinned".into());
        let pinned_member = BrowserTab::from(&tab);
        tab.runtime_id = 3;
        tab.pinned_url = Some("https://example.test/".into());
        let individual_pin = BrowserTab::from(&tab);
        tab.runtime_id = 4;
        tab.group_id = None;
        tab.pinned_url = None;
        let ungrouped = BrowserTab::from(&tab);
        let tabs = [member, pinned_member, individual_pin, ungrouped];
        let groups = [
            SavedTabGroup {
                id: "first".into(),
                name: "Research".into(),
                theme: SpaceTheme::Forest,
                collapsed: true,
                pinned: false,
            },
            SavedTabGroup {
                id: "pinned".into(),
                name: "Work".into(),
                theme: SpaceTheme::Ocean,
                collapsed: false,
                pinned: true,
            },
        ];
        let items = visible_items(&tabs, &groups, 1);
        assert!(matches!(items.as_slice(), [
            TabListItem::Group(group, false),
            TabListItem::Tab(tab, Some(SpaceTheme::Ocean)),
            TabListItem::Tab(ungrouped, None),
            TabListItem::Group(active, true),
        ] if group.id == "pinned" && tab.id == 2 && ungrouped.id == 4 && active.id == "first"));
        assert_eq!(items.iter().position(|item| item.represents(1)), Some(3));
    }
}
