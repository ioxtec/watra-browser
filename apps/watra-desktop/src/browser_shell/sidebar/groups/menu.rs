use super::{BrowserShell, chrome};
use crate::{
    browser_shell::tab_groups::GroupChange,
    platform::macos::{context_menu, text_prompt},
    session_store::MAX_TABS_PER_SPACE,
    space_appearance::SpaceTheme,
};
use gpui::{prelude::*, *};

#[derive(Clone, PartialEq, Eq)]
pub(in crate::browser_shell) enum GroupMenu {
    Tab(u64),
    Group(String),
}

pub(in crate::browser_shell::sidebar) fn render(
    shell: &BrowserShell,
    cx: &mut Context<BrowserShell>,
) -> Option<AnyElement> {
    let palette = shell.chrome();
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
        .border_color(rgb(palette.border))
        .bg(shell.menu_background(palette.panel))
        .shadow_lg()
        .text_sm();
    let (heading, options) = menu_options(shell, shell.tab_group_menu.as_ref()?)?;
    let space_id = &shell.space_id;
    let items = options
        .into_iter()
        .map(|entry| match entry {
            MenuEntry::Action(option) => {
                let swatch = option.swatch;
                option_button(option, space_id, palette, cx).when_some(swatch, |row, theme| {
                    row.text_color(rgb(crate::space_appearance::SpaceAppearance {
                        theme,
                        ..Default::default()
                    }
                    .accent_text_on(palette.panel)))
                })
            }
            MenuEntry::Colors(_, colors) => div()
                .id("group-colors")
                .flex()
                .flex_wrap()
                .gap_1()
                .px_2()
                .children(colors.into_iter().map(|option| {
                    let theme = option.swatch.expect("Color entries have a swatch");
                    let label = option.label.clone();
                    let checked = option.checked;
                    option_button(
                        MenuOption {
                            label: String::new(),
                            ..option
                        },
                        space_id,
                        palette,
                        cx,
                    )
                    .size(px(17.))
                    .p_0()
                    .rounded_full()
                    .bg(rgb(theme.accent()))
                    .when(checked, |dot| {
                        dot.border_2().border_color(rgb(palette.text))
                    })
                    .tooltip(move |_, cx| {
                        cx.new(|_| chrome::Tooltip(label.clone(), palette)).into()
                    })
                })),
        })
        .collect::<Vec<_>>();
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
                palette,
                cx,
                |shell, _, _| {
                    shell.tab_group_menu = None;
                },
            )),
    );
    Some(menu.children(items).into_any_element())
}

#[derive(Clone)]
enum MenuAction {
    Prompt(GroupMenu),
    Change(GroupChange),
}

struct MenuOption {
    id: String,
    label: String,
    action: MenuAction,
    swatch: Option<SpaceTheme>,
    checked: bool,
}

impl MenuOption {
    fn new(id: impl Into<String>, label: String, action: MenuAction) -> Self {
        Self {
            id: id.into(),
            label,
            action,
            swatch: None,
            checked: false,
        }
    }
}

enum MenuEntry {
    Action(MenuOption),
    Colors(String, Vec<MenuOption>),
}

fn menu_options(shell: &BrowserShell, target: &GroupMenu) -> Option<(String, Vec<MenuEntry>)> {
    let text = |key| shell.localization.text(key);
    match target {
        GroupMenu::Tab(id) => {
            let tab = shell.tabs.iter().find(|tab| tab.id == *id)?;
            let mut options = Vec::new();
            if shell.tab_groups.len() < MAX_TABS_PER_SPACE {
                options.push(MenuOption::new(
                    "group-create",
                    text("tab-group-create"),
                    MenuAction::Prompt(target.clone()),
                ));
            }
            if tab.group_id.is_some() {
                options.push(MenuOption::new(
                    "group-remove-tab",
                    text("tab-group-remove-tab"),
                    MenuAction::Change(GroupChange::Assign {
                        tab: *id,
                        group: None,
                    }),
                ));
            }
            options.extend(
                shell
                    .tab_groups
                    .iter()
                    .filter(|group| Some(&group.id) != tab.group_id.as_ref())
                    .map(|group| {
                        let mut option = MenuOption::new(
                            format!("group-assign-{}", group.id),
                            group.name.clone(),
                            MenuAction::Change(GroupChange::Assign {
                                tab: *id,
                                group: Some(group.id.clone()),
                            }),
                        );
                        option.swatch = Some(group.theme);
                        option
                    }),
            );
            Some((
                tab.title.clone(),
                options.into_iter().map(MenuEntry::Action).collect(),
            ))
        }
        GroupMenu::Group(id) => {
            let group = shell.tab_groups.iter().find(|group| &group.id == id)?;
            let palette = SpaceTheme::ALL
                .into_iter()
                .map(|theme| {
                    let label = text(match theme {
                        SpaceTheme::Slate => "tab-group-color-slate",
                        SpaceTheme::Rose => "tab-group-color-rose",
                        SpaceTheme::Lavender => "tab-group-color-lavender",
                        SpaceTheme::Ocean => "tab-group-color-ocean",
                        SpaceTheme::Forest => "tab-group-color-forest",
                        SpaceTheme::Amber => "tab-group-color-amber",
                        SpaceTheme::Charcoal => "tab-group-color-charcoal",
                        SpaceTheme::Clay => "tab-group-color-clay",
                    });
                    let mut option = MenuOption::new(
                        format!("group-color-{theme:?}"),
                        label,
                        MenuAction::Change(GroupChange::SetTheme(id.clone(), theme)),
                    );
                    option.swatch = Some(theme);
                    option.checked = group.theme == theme;
                    option
                })
                .collect();
            let pin_label = if group.pinned {
                "tab-group-unpin"
            } else {
                "tab-group-pin"
            };
            Some((
                group.name.clone(),
                vec![
                    MenuEntry::Action(MenuOption::new(
                        "group-rename",
                        text("space-rename"),
                        MenuAction::Prompt(target.clone()),
                    )),
                    MenuEntry::Action(MenuOption::new(
                        "group-pin",
                        text(pin_label),
                        MenuAction::Change(GroupChange::TogglePinned(id.clone())),
                    )),
                    MenuEntry::Colors(text("tab-group-color"), palette),
                    MenuEntry::Action(MenuOption::new(
                        "group-dissolve",
                        text("tab-group-dissolve"),
                        MenuAction::Change(GroupChange::Dissolve(id.clone())),
                    )),
                ],
            ))
        }
    }
}

fn option_button(
    option: MenuOption,
    space_id: &str,
    palette: crate::chrome_theme::ChromePalette,
    cx: &mut Context<BrowserShell>,
) -> Stateful<Div> {
    let space_id = space_id.to_owned();
    action(
        option.id,
        option.label,
        palette,
        cx,
        move |shell, window, cx| {
            run_menu_action(shell, &space_id, option.action.clone(), window, cx);
        },
    )
}

fn run_menu_action(
    shell: &mut BrowserShell,
    space_id: &str,
    action: MenuAction,
    window: &Window,
    cx: &mut Context<BrowserShell>,
) {
    if shell.space_id != space_id {
        return;
    }
    shell.tab_group_menu = None;
    match action {
        MenuAction::Prompt(target) => shell.prompt_tab_group_name(target, window, cx),
        MenuAction::Change(change) => shell.change_tab_group(space_id, change),
    }
}

pub(in crate::browser_shell) fn open_menu(
    shell: &mut BrowserShell,
    target: GroupMenu,
    position: Point<Pixels>,
    window: &Window,
    cx: &mut Context<BrowserShell>,
) {
    shell.space_picker_open = false;
    if !shell.top_tabs {
        shell.tab_group_menu = (shell.tab_group_menu.as_ref() != Some(&target)).then_some(target);
        cx.notify();
        return;
    }
    let Some((_, options)) = menu_options(shell, &target) else {
        return;
    };
    if options.is_empty() {
        return;
    }
    let item = |option: MenuOption| context_menu::Entry::Action {
        title: option.label,
        checked: option.checked,
        action: option.action,
    };
    let entries = options
        .into_iter()
        .map(|entry| match entry {
            MenuEntry::Action(option) => item(option),
            MenuEntry::Colors(title, palette) => context_menu::Entry::Submenu {
                title,
                entries: palette.into_iter().map(item).collect(),
            },
        })
        .collect();
    let space_id = shell.space_id.clone();
    let mut async_window = window.to_async(cx);
    context_menu::show(window, position, entries, cx, move |action| {
        let _ = async_window.update_root(|view, window, app| {
            if let Ok(shell) = view.downcast::<BrowserShell>() {
                shell.update(app, |shell, cx| {
                    run_menu_action(shell, &space_id, action, window, cx);
                    cx.notify();
                });
            }
        });
    });
}

fn action(
    id: impl Into<SharedString>,
    label: String,
    palette: crate::chrome_theme::ChromePalette,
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
        .hover(|style| style.bg(rgba(palette.hover)))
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
        text_prompt::show(
            window,
            &self.localization.text(title),
            old_name,
            None,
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
