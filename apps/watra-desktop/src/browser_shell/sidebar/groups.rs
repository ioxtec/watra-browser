use super::{BrowserShell, chrome, tab_row};
use crate::{
    browser_shell::tab_groups::GroupChange,
    platform::macos::space_name_prompt,
    session_store::{MAX_TABS_PER_SPACE, SavedTabGroup},
    space_appearance::SpaceTheme,
};
use gpui::{prelude::*, *};
use std::collections::HashMap;

#[derive(Clone, PartialEq, Eq)]
pub(in crate::browser_shell) enum GroupMenu {
    Tab(u64),
    Group(String),
}

pub(super) struct TabDrag {
    space_id: String,
    tab_id: u64,
    group_id: Option<String>,
    title: String,
}

struct DragLabel(String);

impl Render for DragLabel {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .max_w(px(190.))
            .px_2()
            .py_1()
            .rounded_md()
            .bg(rgb(0x292d33))
            .text_color(rgb(chrome::TEXT))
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
    row.on_drag(
        TabDrag {
            space_id: shell.space_id.clone(),
            tab_id: tab.id,
            group_id: tab.group_id.clone(),
            title: tab.title.clone(),
        },
        |drag, _, _, cx| cx.new(|_| DragLabel(drag.title.clone())),
    )
}

pub(super) fn rows(shell: &BrowserShell, cx: &mut Context<BrowserShell>) -> Vec<AnyElement> {
    let mut groups = HashMap::<&str, Vec<_>>::new();
    let mut ungrouped = Vec::new();
    for tab in shell.tabs.iter().filter(|tab| tab.pinned_url.is_none()) {
        if let Some(id) = tab.group_id.as_deref() {
            groups.entry(id).or_default().push(tab);
        } else {
            ungrouped.push(tab);
        }
    }

    let mut rows = Vec::new();
    for pinned in [true, false] {
        for group in shell
            .tab_groups
            .iter()
            .filter(|group| group.pinned == pinned)
        {
            let tabs = groups.remove(group.id.as_str()).unwrap_or_default();
            let active = tabs.iter().any(|tab| tab.id == shell.active_tab);
            rows.push(header(shell, group, active, cx).into_any_element());
            if !group.collapsed {
                rows.extend(tabs.into_iter().map(|tab| {
                    div()
                        .ml(px(10.))
                        .border_l_1()
                        .border_color(chrome::tint(group.theme.accent(), 0.4))
                        .child(tab_row(shell, tab, None, cx))
                        .into_any_element()
                }));
            }
        }
        if pinned {
            rows.extend(
                ungrouped
                    .drain(..)
                    .map(|tab| tab_row(shell, tab, None, cx).into_any_element()),
            );
        }
    }
    rows
}

fn header(
    shell: &BrowserShell,
    group: &SavedTabGroup,
    active: bool,
    cx: &mut Context<BrowserShell>,
) -> impl IntoElement {
    let space_id = shell.space_id.clone();
    let id = group.id.clone();
    let menu_id = id.clone();
    let target_id = id.clone();
    let target_space = space_id.clone();
    let highlight_id = id.clone();
    let highlight_space = space_id.clone();
    let highlight = chrome::tint(group.theme.accent(), 0.26);
    let accent = rgb(group.theme.accent());
    let label = shell.localization.text("tab-group-options");
    div()
        .id(ElementId::Name(format!("tab-group-{id}").into()))
        .relative()
        .h(px(30.))
        .flex_shrink_0()
        .px_2()
        .rounded_md()
        .flex()
        .gap_2()
        .items_center()
        .cursor_pointer()
        .hover(|style| style.bg(rgba(chrome::HOVER)))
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
                .hover(|style| style.bg(rgba(chrome::PRESSED)))
                .tooltip(move |_, cx| cx.new(|_| chrome::Tooltip(label.clone())).into())
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |shell, _, _, cx| {
                        cx.stop_propagation();
                        shell.open_tab_group_menu(GroupMenu::Group(menu_id.clone()));
                        cx.notify();
                    }),
                )
                .child(chrome::icon(chrome::Icon::Menu, rgb(chrome::MUTED))),
        )
        .when(active && group.collapsed, |row| {
            row.child(shell.tab_list_scroll.measure_active_tab(shell.active_tab))
        })
}

pub(super) fn menu(shell: &BrowserShell, cx: &mut Context<BrowserShell>) -> Option<AnyElement> {
    let mut menu = div()
        .id("tab-group-menu")
        .occlude()
        .absolute()
        .bottom(px(76.))
        .left(px(10.))
        .right(px(10.))
        .max_h(px(240.))
        .overflow_y_scroll()
        .p_2()
        .flex()
        .flex_col()
        .gap_1()
        .rounded(px(9.))
        .border_1()
        .border_color(rgb(0x505762))
        .bg(rgb(0x292d33))
        .shadow_lg()
        .text_sm();
    let (heading, items) = match shell.tab_group_menu.as_ref()? {
        GroupMenu::Tab(id) => {
            let tab = shell.tabs.iter().find(|tab| tab.id == *id)?;
            (
                tab.title.clone(),
                assignment_actions(shell, *id, tab.group_id.as_deref(), cx),
            )
        }
        GroupMenu::Group(id) => {
            let group = shell.tab_groups.iter().find(|group| group.id == *id)?;
            (group.name.clone(), group_actions(shell, group, cx))
        }
    };
    menu = menu.child(
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .px_2()
                    .child(heading),
            )
            .child(action(
                "dismiss-tab-group-menu",
                "×".into(),
                cx,
                |shell, _, _| {
                    shell.tab_group_menu = None;
                },
            )),
    );
    Some(menu.children(items).into_any_element())
}

fn assignment_actions(
    shell: &BrowserShell,
    id: u64,
    group_id: Option<&str>,
    cx: &mut Context<BrowserShell>,
) -> Vec<Stateful<Div>> {
    let mut actions = Vec::new();
    if shell.tab_groups.len() < MAX_TABS_PER_SPACE {
        actions.push(action(
            "group-create",
            shell.localization.text("tab-group-create"),
            cx,
            move |shell, window, cx| {
                shell.prompt_tab_group_name(GroupMenu::Tab(id), window, cx);
            },
        ));
    }
    if group_id.is_some() {
        actions.push(change_action(
            shell,
            "group-remove-tab",
            shell.localization.text("tab-group-remove-tab"),
            cx,
            move || GroupChange::Assign {
                tab: id,
                group: None,
            },
        ));
    }
    actions.extend(
        shell
            .tab_groups
            .iter()
            .filter(|group| Some(group.id.as_str()) != group_id)
            .map(|group| {
                let group_id = group.id.clone();
                change_action(
                    shell,
                    format!("group-assign-{group_id}"),
                    group.name.clone(),
                    cx,
                    move || GroupChange::Assign {
                        tab: id,
                        group: Some(group_id.clone()),
                    },
                )
                .text_color(rgb(group.theme.accent()))
            }),
    );
    actions
}

fn group_actions(
    shell: &BrowserShell,
    group: &SavedTabGroup,
    cx: &mut Context<BrowserShell>,
) -> Vec<Stateful<Div>> {
    let id = group.id.clone();
    let rename_id = id.clone();
    let pin_id = id.clone();
    let pin_label = if group.pinned {
        "tab-group-unpin"
    } else {
        "tab-group-pin"
    };
    let mut actions = vec![
        action(
            "group-rename",
            shell.localization.text("space-rename"),
            cx,
            move |shell, window, cx| {
                shell.prompt_tab_group_name(GroupMenu::Group(rename_id.clone()), window, cx);
            },
        ),
        change_action(
            shell,
            "group-pin",
            shell.localization.text(pin_label),
            cx,
            move || GroupChange::TogglePinned(pin_id.clone()),
        ),
    ];
    let colors = div().id("group-colors").flex().flex_wrap().gap_1().px_2();
    actions.push(colors.children(SpaceTheme::ALL.into_iter().map(|theme| {
        let id = id.clone();
        let label = shell.localization.text(match theme {
            SpaceTheme::Slate => "tab-group-color-slate",
            SpaceTheme::Rose => "tab-group-color-rose",
            SpaceTheme::Lavender => "tab-group-color-lavender",
            SpaceTheme::Ocean => "tab-group-color-ocean",
            SpaceTheme::Forest => "tab-group-color-forest",
            SpaceTheme::Amber => "tab-group-color-amber",
            SpaceTheme::Charcoal => "tab-group-color-charcoal",
            SpaceTheme::Clay => "tab-group-color-clay",
        });
        change_action(
            shell,
            format!("group-color-{theme:?}"),
            String::new(),
            cx,
            move || GroupChange::SetTheme(id.clone(), theme),
        )
        .size(px(17.))
        .p_0()
        .rounded_full()
        .bg(rgb(theme.accent()))
        .when(group.theme == theme, |dot| {
            dot.border_2().border_color(rgb(0xffffff))
        })
        .tooltip(move |_, cx| cx.new(|_| chrome::Tooltip(label.clone())).into())
    })));
    actions.push(change_action(
        shell,
        "group-dissolve",
        shell.localization.text("tab-group-dissolve"),
        cx,
        move || GroupChange::Dissolve(id.clone()),
    ));
    actions
}

fn change_action(
    shell: &BrowserShell,
    id: impl Into<SharedString>,
    label: String,
    cx: &mut Context<BrowserShell>,
    change: impl Fn() -> GroupChange + 'static,
) -> Stateful<Div> {
    let space_id = shell.space_id.clone();
    action(id, label, cx, move |shell, _, _| {
        shell.tab_group_menu = None;
        shell.change_tab_group(&space_id, change());
    })
}

fn action(
    id: impl Into<SharedString>,
    label: String,
    cx: &mut Context<BrowserShell>,
    run: impl Fn(&mut BrowserShell, &Window, &mut Context<BrowserShell>) + 'static,
) -> Stateful<Div> {
    div()
        .id(ElementId::Name(id.into()))
        .flex_shrink_0()
        .px_2()
        .py_1()
        .rounded_md()
        .min_w_0()
        .overflow_hidden()
        .text_ellipsis()
        .whitespace_nowrap()
        .cursor_pointer()
        .hover(|style| style.bg(rgba(chrome::HOVER)))
        .child(label)
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |shell, _, window, cx| {
                cx.stop_propagation();
                run(shell, window, cx);
                cx.notify();
            }),
        )
}

impl BrowserShell {
    pub(super) fn open_tab_group_menu(&mut self, menu: GroupMenu) {
        self.space_picker_open = false;
        self.tab_group_menu = (self.tab_group_menu.as_ref() != Some(&menu)).then_some(menu);
    }

    fn prompt_tab_group_name(
        &mut self,
        target: GroupMenu,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.tab_group_menu = None;
        let (title, old_name) = match &target {
            GroupMenu::Tab(_) => ("tab-group-create-title", ""),
            GroupMenu::Group(id) => {
                let Some(group) = self.tab_groups.iter().find(|group| group.id == *id) else {
                    return;
                };
                ("tab-group-rename-title", group.name.as_str())
            }
        };
        let space_id = self.space_id.clone();
        let async_window = window.to_async(cx);
        let executor = cx.foreground_executor().clone();
        space_name_prompt::show(
            window,
            &self.localization.text(title),
            old_name,
            &self.localization.text("space-rename-save"),
            &self.localization.text("space-cancel"),
            move |name| {
                let mut window = async_window.clone();
                let space_id = space_id.clone();
                let name = name.trim().to_owned();
                let change = match &target {
                    GroupMenu::Tab(tab) => GroupChange::Create { tab: *tab, name },
                    GroupMenu::Group(id) => GroupChange::Rename(id.clone(), name),
                };
                executor
                    .spawn(async move {
                        let _ = window.update_root(|view, _, app| {
                            if let Ok(shell) = view.downcast::<Self>() {
                                shell.update(app, |shell, cx| {
                                    shell.change_tab_group(&space_id, change);
                                    cx.notify();
                                });
                            }
                        });
                    })
                    .detach();
            },
        );
    }
}
