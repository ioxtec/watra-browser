mod permissions;
mod privacy;
use crate::{
    address_layout::{AddressAlignment, ToolbarLayout},
    browser_shell::BrowserShell,
    chrome_theme::{ChromePalette, ColorScheme},
    localization::Localization,
    space_appearance::{SpaceAppearance, SpaceIcon, SpaceTheme},
};
use gpui::{prelude::*, *};

pub(crate) fn open(browser_window: WindowHandle<BrowserShell>, cx: &mut App) {
    open_section(browser_window, None, cx);
}

pub(crate) fn open_about(browser_window: WindowHandle<BrowserShell>, cx: &mut App) {
    open_section(browser_window, Some(Section::About), cx);
}

fn open_section(
    browser_window: WindowHandle<BrowserShell>,
    section: Option<Section>,
    cx: &mut App,
) {
    let Ok((existing, title)) = browser_window.read_with(cx, |shell, _| {
        (
            shell.settings_window,
            shell.localization.text("settings-title"),
        )
    }) else {
        return;
    };
    if let Some(existing) = existing
        && existing
            .update(cx, |view, window, cx| {
                if let Some(section) = section {
                    view.section = section;
                    cx.notify();
                }
                window.activate_window();
            })
            .is_ok()
    {
        return;
    }
    let bounds = Bounds::centered(None, size(px(820.), px(620.)), cx);
    if let Ok(handle) = cx.open_window(
        WindowOptions {
            titlebar: Some(TitlebarOptions {
                title: Some(title.into()),
                ..Default::default()
            }),
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(680.), px(480.))),
            ..Default::default()
        },
        move |_, cx| {
            cx.new(|cx| SettingsView::new(browser_window, section.unwrap_or(Section::General), cx))
        },
    ) {
        let _ = browser_window.update(cx, |shell, _, _| {
            shell.settings_window = Some(handle);
        });
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Section {
    General,
    Appearance,
    Tabs,
    Spaces,
    Privacy,
    Permissions,
    Shortcuts,
    About,
}

impl Section {
    const ALL: [Self; 8] = [
        Self::General,
        Self::Appearance,
        Self::Tabs,
        Self::Spaces,
        Self::Privacy,
        Self::Permissions,
        Self::Shortcuts,
        Self::About,
    ];

    fn key(self) -> &'static str {
        match self {
            Self::General => "settings-general",
            Self::Appearance => "settings-appearance",
            Self::Tabs => "settings-tabs",
            Self::Spaces => "settings-spaces",
            Self::Privacy => "settings-privacy",
            Self::Permissions => "settings-permissions",
            Self::Shortcuts => "settings-shortcuts",
            Self::About => "settings-about",
        }
    }

    fn glyph(self) -> &'static str {
        match self {
            Self::General => "⚙",
            Self::Appearance => "◐",
            Self::Tabs => "▤",
            Self::Spaces => "◈",
            Self::Privacy => "◇",
            Self::Permissions => "⚿",
            Self::Shortcuts => "⌘",
            Self::About => "ⓘ",
        }
    }
}

#[derive(Default)]
struct BrowserSettingsState {
    site_data: crate::site_data::Overview,
    sidebar_open: bool,
    translucent_chrome: bool,
    search_engine: crate::address_input::SearchEngine,
    color_scheme: ColorScheme,
    page_darkening: crate::page_darkening::PageDarkening,
    page_darkening_host: Option<String>,
    palette: ChromePalette,
    translucent_menus: bool,
    roomy_tabs: bool,
    large_tab_labels: bool,
    toolbar_layout: ToolbarLayout,
    can_reset_browser_layout: bool,
    chrome_appearance_save_failed: bool,
    new_tabs_first: bool,
    tab_suspension: bool,
    tab_suspension_available: bool,
    tab_suspension_save_failed: bool,
    top_tabs: bool,
    tab_layout_save_failed: bool,
    automatic_picture_in_picture: bool,
    picture_in_picture_setting_save_failed: bool,
    tab_order_save_failed: bool,
    tab_count: usize,
    space_count: usize,
    active_space_id: String,
    active_space_name: String,
    appearance: SpaceAppearance,
    appearance_save_failed: bool,
    accent_invalid: bool,
    icon_invalid: bool,
    background_invalid: bool,
}

/// Settings only calls existing browser actions; the browser owns persisted state.
pub(crate) struct SettingsView {
    privacy: privacy::Privacy,
    browser_window: WindowHandle<BrowserShell>,
    localization: Localization,
    section: Section,
    palette: ChromePalette,
    search_save_failed: bool,
    permission_error: Option<String>,
    _browser_subscription: Option<Subscription>,
}

impl SettingsView {
    fn new(
        browser_window: WindowHandle<BrowserShell>,
        section: Section,
        cx: &mut Context<Self>,
    ) -> Self {
        // Space and tab changes originate in the browser window, so redraw settings when it changes.
        let browser_subscription = browser_window
            .entity(cx)
            .ok()
            .map(|browser| cx.observe(&browser, |_, _, cx| cx.notify()));
        Self {
            browser_window,
            privacy: Default::default(),
            localization: Localization::from_system(),
            section,
            palette: ChromePalette::default(),
            search_save_failed: false,
            permission_error: None,
            _browser_subscription: browser_subscription,
        }
    }

    fn browser_state(&self, cx: &App) -> BrowserSettingsState {
        self.browser_window
            .read_with(cx, |shell, _| {
                let spaces = shell.spaces();
                let active = spaces.iter().find(|(_, _, _, selected)| *selected);
                BrowserSettingsState {
                    site_data: shell.site_overview(),
                    sidebar_open: shell.sidebar_open(),
                    translucent_chrome: shell.translucent_chrome(),
                    search_engine: shell.search_engine(),
                    color_scheme: shell.color_scheme(),
                    page_darkening: shell.page_darkening().clone(),
                    page_darkening_host: shell
                        .current_page_url()
                        .filter(|_| !shell.is_private())
                        .as_deref()
                        .and_then(crate::page_darkening::hostname),
                    palette: shell.chrome(),
                    translucent_menus: shell.translucent_menus(),
                    roomy_tabs: shell.roomy_tabs(),
                    large_tab_labels: shell.large_tab_labels(),
                    toolbar_layout: shell.toolbar_layout(),
                    can_reset_browser_layout: !shell.browser_layout_is_default(),
                    chrome_appearance_save_failed: shell.chrome_appearance_save_failed(),
                    new_tabs_first: shell.new_tabs_first(),
                    tab_suspension: shell.tab_suspension_enabled(),
                    tab_suspension_available: shell.tab_suspension_available(),
                    tab_suspension_save_failed: shell.tab_suspension_save_failed(),
                    top_tabs: shell.top_tabs(),
                    tab_layout_save_failed: shell.tab_layout_save_failed(),
                    automatic_picture_in_picture: shell.automatic_picture_in_picture(),
                    picture_in_picture_setting_save_failed: shell
                        .picture_in_picture_setting_save_failed(),
                    tab_order_save_failed: shell.tab_order_save_failed(),
                    tab_count: shell.tabs.len(),
                    space_count: spaces.len(),
                    active_space_id: shell.active_space_id().into(),
                    active_space_name: active
                        .map_or(String::new(), |(_, name, _, _)| (*name).into()),
                    appearance: active
                        .map_or(SpaceAppearance::default(), |(_, _, theme, _)| *theme),
                    appearance_save_failed: shell.space_appearance_save_failed(),
                    accent_invalid: shell.space_accent_invalid(),
                    icon_invalid: shell.space_icon_invalid(),
                    background_invalid: shell.space_background_invalid(),
                }
            })
            .unwrap_or_default()
    }

    fn text(&self, key: &str) -> String {
        self.localization.text(key)
    }

    fn navigation(&self, cx: &mut Context<Self>) -> Div {
        let mut navigation = div()
            .w(px(206.))
            .h_full()
            .flex_shrink_0()
            .p_4()
            .pt(px(50.))
            .flex()
            .flex_col()
            .gap_1()
            .bg(rgb(self.palette.sidebar))
            .border_r_1()
            .border_color(rgb(self.palette.border));

        for section in Section::ALL {
            let selected = self.section == section;
            navigation = navigation.child(
                div()
                    .id(ElementId::Name(
                        format!("settings-nav-{}", section.key()).into(),
                    ))
                    .h(px(34.))
                    .px_3()
                    .flex()
                    .items_center()
                    .gap_3()
                    .rounded(px(8.))
                    .cursor_pointer()
                    .when(selected, |item| item.bg(rgb(self.palette.selected)))
                    .when(!selected, |item| {
                        item.hover(|style| style.bg(rgb(self.palette.control_hover)))
                    })
                    .text_color(rgb(if selected {
                        self.palette.text
                    } else {
                        self.palette.muted
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.privacy = Default::default();
                        this.section = section;
                        cx.notify();
                    }))
                    .child(div().w(px(17.)).text_center().child(section.glyph()))
                    .child(self.text(section.key())),
            );
        }
        navigation
    }

    fn card(&self, title: &str, detail: &str) -> Div {
        div()
            .p_4()
            .rounded(px(11.))
            .bg(rgb(self.palette.panel))
            .border_1()
            .border_color(rgb(self.palette.border))
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .w_full()
                    .font_weight(FontWeight::MEDIUM)
                    .child(self.text(title)),
            )
            .child(
                div()
                    .w_full()
                    .text_size(px(13.))
                    .text_color(rgb(self.palette.muted))
                    .child(self.text(detail)),
            )
    }

    fn value_row(&self, label: &str, value: String) -> Div {
        div()
            .h(px(42.))
            .flex()
            .items_center()
            .justify_between()
            .child(self.text(label))
            .child(div().text_color(rgb(self.palette.muted)).child(value))
    }

    fn tab_toggle(
        &self,
        id: &'static str,
        title: &str,
        detail: &str,
        on: bool,
        toggle: fn(&mut BrowserShell, &Window),
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let browser_window = self.browser_window;
        div()
            .id(id)
            .p_4()
            .rounded(px(11.))
            .bg(rgb(self.palette.panel))
            .border_1()
            .border_color(rgb(self.palette.border))
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .cursor_pointer()
            .on_click(cx.listener(move |_, _, _, cx| {
                let _ = browser_window.update(cx, |shell, window, cx| {
                    toggle(shell, window);
                    cx.notify();
                });
                cx.notify();
            }))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .flex_col()
                    .gap_1()
                    .child(self.text(title))
                    .child(
                        div()
                            .text_size(px(13.))
                            .text_color(rgb(self.palette.muted))
                            .child(self.text(detail)),
                    ),
            )
            .child(
                div()
                    .w(px(46.))
                    .h(px(26.))
                    .flex_shrink_0()
                    .rounded_full()
                    .bg(rgb(if on { 0x728eaf } else { 0x555a63 }))
                    .flex()
                    .items_center()
                    .when(on, |track| track.justify_end())
                    .when(!on, |track| track.justify_start())
                    .px_1()
                    .child(div().size(px(18.)).rounded_full().bg(rgb(0xffffff))),
            )
    }

    fn search_picker(&self, state: &BrowserSettingsState, cx: &mut Context<Self>) -> Div {
        let browser = self.browser_window;
        let choices = crate::address_input::SearchEngine::ALL
            .into_iter()
            .map(|engine| {
                let selected = state.search_engine == engine;
                appearance_button(self.palette, engine.name())
                    .when(selected, |button| button.bg(rgb(self.palette.selected)))
                    .child(if selected {
                        format!("✓ {}", engine.name())
                    } else {
                        engine.name().to_owned()
                    })
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.search_save_failed = !browser
                            .update(cx, |shell, _, cx| {
                                let saved = shell.set_search_engine(engine);
                                cx.notify();
                                saved
                            })
                            .unwrap_or(false);
                        cx.notify();
                    }))
            });
        self.card("settings-search", "settings-search-detail")
            .child(div().mt_2().flex().flex_wrap().gap_2().children(choices))
            .when(self.search_save_failed, |card| {
                card.child(
                    div()
                        .text_sm()
                        .text_color(rgb(self.palette.warning))
                        .child(self.text("settings-search-failed")),
                )
            })
    }

    fn color_scheme_picker(&self, current: ColorScheme, cx: &mut Context<Self>) -> Div {
        let browser = self.browser_window;
        let palette = self.palette;
        self.card("settings-color-scheme", "settings-color-scheme-detail")
            .child(
                div()
                    .mt_2()
                    .flex()
                    .gap_2()
                    .children(ColorScheme::ALL.into_iter().map(|scheme| {
                        let chosen = scheme == current;
                        div()
                            .id(scheme.key())
                            .px_3()
                            .py_2()
                            .rounded_md()
                            .border_1()
                            .border_color(rgb(if chosen {
                                palette.muted
                            } else {
                                palette.border
                            }))
                            .bg(rgb(if chosen {
                                palette.selected
                            } else {
                                palette.control
                            }))
                            .when(!chosen, |button| {
                                button
                                    .cursor_pointer()
                                    .hover(|style| style.bg(rgb(palette.control_hover)))
                                    .on_click(cx.listener(move |_, _, _, cx| {
                                        let _ = browser.update(cx, |shell, window, cx| {
                                            shell.set_color_scheme(scheme, window);
                                            cx.notify();
                                        });
                                    }))
                            })
                            .child(self.text(scheme.key()))
                    })),
            )
    }

    fn darkening_exception_row(
        &self,
        hostname: &str,
        is_exception: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let browser = self.browser_window;
        let target = hostname.to_owned();
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .child(div().min_w_0().truncate().child(hostname.to_owned()))
            .child(
                div()
                    .id(ElementId::Name(format!("page-darkening-{hostname}").into()))
                    .flex_shrink_0()
                    .px_3()
                    .py_2()
                    .rounded_md()
                    .cursor_pointer()
                    .bg(rgb(self.palette.control))
                    .hover(|style| style.bg(rgb(self.palette.control_hover)))
                    .child(self.text(if is_exception {
                        "settings-page-darkening-remove"
                    } else {
                        "settings-page-darkening-exclude"
                    }))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        let _ = browser.update(cx, |shell, _, cx| {
                            shell.set_page_darkening_exception(target.clone(), !is_exception);
                            cx.notify();
                        });
                    })),
            )
    }

    fn darkening_exceptions(&self, state: &BrowserSettingsState, cx: &mut Context<Self>) -> Div {
        let settings = &state.page_darkening;
        let current = state
            .page_darkening_host
            .as_ref()
            .filter(|hostname| settings.enabled && !settings.exceptions.contains(*hostname));
        self.card(
            "settings-page-darkening-exceptions",
            "settings-page-darkening-exceptions-detail",
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .when_some(current, |rows, host| {
                    rows.child(self.darkening_exception_row(host, false, cx))
                })
                .children(
                    settings
                        .exceptions
                        .iter()
                        .map(|host| self.darkening_exception_row(host, true, cx)),
                ),
        )
    }

    fn address_alignment_picker(&self, current: AddressAlignment, cx: &mut Context<Self>) -> Div {
        let browser = self.browser_window;
        let choices = [
            (AddressAlignment::Left, "settings-address-left"),
            (AddressAlignment::Center, "settings-address-center"),
            (AddressAlignment::Right, "settings-address-right"),
        ];
        self.card(
            "settings-address-alignment",
            "settings-address-alignment-detail",
        )
        .child(
            div()
                .mt_2()
                .flex()
                .flex_wrap()
                .gap_2()
                .children(choices.map(|(alignment, label)| {
                    let selected = alignment == current;
                    div()
                        .id(label)
                        .px_3()
                        .py_2()
                        .rounded_md()
                        .border_1()
                        .border_color(rgb(if selected {
                            self.palette.muted
                        } else {
                            self.palette.border
                        }))
                        .bg(rgb(if selected {
                            self.palette.selected
                        } else {
                            self.palette.control
                        }))
                        .when(!selected, |button| {
                            button
                                .cursor_pointer()
                                .hover(|style| style.bg(rgb(self.palette.control_hover)))
                                .on_click(cx.listener(move |_, _, _, cx| {
                                    let _ = browser.update(cx, |shell, window, cx| {
                                        let mut layout = shell.toolbar_layout();
                                        layout.address_alignment = alignment;
                                        shell.set_toolbar_layout(layout, window);
                                        cx.notify();
                                    });
                                    cx.notify();
                                }))
                        })
                        .child(self.text(label))
                })),
        )
    }

    fn reset_layout_button(&self, enabled: bool, cx: &mut Context<Self>) -> Div {
        let browser_window = self.browser_window;
        self.card("settings-reset-layout", "settings-reset-layout-detail")
            .items_start()
            .child(
                div()
                    .id("settings-reset-layout-button")
                    .mt_2()
                    .px_3()
                    .py_2()
                    .rounded_md()
                    .bg(rgb(self.palette.control))
                    .child(self.text("settings-restore-defaults"))
                    .when(!enabled, |button| button.opacity(0.5))
                    .when(enabled, |button| {
                        button
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(self.palette.control_hover)))
                            .on_click(cx.listener(move |_, _, _, cx| {
                                let _ = browser_window.update(cx, |shell, window, cx| {
                                    shell.reset_browser_layout(window);
                                    cx.notify();
                                });
                            }))
                    }),
            )
    }

    fn content(&self, state: &BrowserSettingsState, cx: &mut Context<Self>) -> AnyElement {
        match self.section {
            Section::General => div()
                .flex()
                .flex_col()
                .gap_3()
                .child(self.search_picker(state, cx))
                .child(self.card("settings-language", "settings-language-detail"))
                .child(self.value_row(
                    "settings-current-language",
                    self.localization.locale().to_string(),
                ))
                .child(self.card("settings-engine", "settings-engine-detail"))
                .child(self.value_row("settings-current-engine", "CEF".into()))
                .into_any_element(),
            Section::Appearance => div()
                .flex()
                .flex_col()
                .gap_3()
                .child(self.color_scheme_picker(state.color_scheme, cx))
                .child(self.tab_toggle(
                    "settings-page-darkening-toggle",
                    "settings-page-darkening",
                    "settings-page-darkening-detail",
                    state.page_darkening.enabled,
                    |shell, _| shell.toggle_page_darkening(),
                    cx,
                ))
                .when(
                    (state.page_darkening.enabled && state.page_darkening_host.is_some())
                        || !state.page_darkening.exceptions.is_empty(),
                    |section| section.child(self.darkening_exceptions(state, cx)),
                )
                .child(self.tab_toggle(
                    "settings-translucent-chrome-toggle",
                    "settings-translucent-chrome",
                    "settings-translucent-chrome-detail",
                    state.translucent_chrome,
                    |shell, _| shell.toggle_translucent_chrome(),
                    cx,
                ))
                .child(self.tab_toggle(
                    "settings-translucent-menus-toggle",
                    "settings-translucent-menus",
                    "settings-translucent-menus-detail",
                    state.translucent_menus,
                    |shell, _| shell.toggle_translucent_menus(),
                    cx,
                ))
                .child(self.tab_toggle(
                    "settings-large-tab-labels-toggle",
                    "settings-large-tab-labels",
                    "settings-large-tab-labels-detail",
                    state.large_tab_labels,
                    |shell, _| shell.toggle_large_tab_labels(),
                    cx,
                ))
                .child(self.tab_toggle(
                    "settings-roomy-tabs-toggle",
                    "settings-roomy-tabs",
                    "settings-roomy-tabs-detail",
                    state.roomy_tabs,
                    |shell, _| shell.toggle_roomy_tabs(),
                    cx,
                ))
                .child(self.tab_toggle(
                    "settings-navigation-controls-toggle",
                    "settings-navigation-controls",
                    "settings-navigation-controls-detail",
                    !state.toolbar_layout.hide_navigation,
                    |shell, window| {
                        let mut layout = shell.toolbar_layout();
                        layout.hide_navigation = !layout.hide_navigation;
                        shell.set_toolbar_layout(layout, window);
                    },
                    cx,
                ))
                .when(!state.toolbar_layout.hide_navigation, |section| {
                    section
                        .child(self.tab_toggle(
                            "settings-navigation-back-toggle",
                            "settings-navigation-back",
                            "settings-navigation-back-detail",
                            !state.toolbar_layout.hide_back,
                            |shell, window| {
                                let mut layout = shell.toolbar_layout();
                                layout.hide_back = !layout.hide_back;
                                shell.set_toolbar_layout(layout, window);
                            },
                            cx,
                        ))
                        .child(self.tab_toggle(
                            "settings-navigation-forward-toggle",
                            "settings-navigation-forward",
                            "settings-navigation-forward-detail",
                            !state.toolbar_layout.hide_forward,
                            |shell, window| {
                                let mut layout = shell.toolbar_layout();
                                layout.hide_forward = !layout.hide_forward;
                                shell.set_toolbar_layout(layout, window);
                            },
                            cx,
                        ))
                        .child(self.tab_toggle(
                            "settings-navigation-reload-toggle",
                            "settings-navigation-reload",
                            "settings-navigation-reload-detail",
                            !state.toolbar_layout.hide_reload,
                            |shell, window| {
                                let mut layout = shell.toolbar_layout();
                                layout.hide_reload = !layout.hide_reload;
                                shell.set_toolbar_layout(layout, window);
                            },
                            cx,
                        ))
                        .child(self.tab_toggle(
                            "settings-navigation-position-toggle",
                            "settings-navigation-position",
                            "settings-navigation-position-detail",
                            state.toolbar_layout.navigation_on_right,
                            |shell, window| {
                                let mut layout = shell.toolbar_layout();
                                layout.navigation_on_right = !layout.navigation_on_right;
                                shell.set_toolbar_layout(layout, window);
                            },
                            cx,
                        ))
                })
                .child(self.tab_toggle(
                    "settings-terminal-button-toggle",
                    "settings-terminal-button",
                    "settings-terminal-button-detail",
                    !state.toolbar_layout.hide_terminal,
                    |shell, window| {
                        let mut layout = shell.toolbar_layout();
                        layout.hide_terminal = !layout.hide_terminal;
                        shell.set_toolbar_layout(layout, window);
                    },
                    cx,
                ))
                .child(self.address_alignment_picker(state.toolbar_layout.address_alignment, cx))
                .child(self.reset_layout_button(state.can_reset_browser_layout, cx))
                .when(state.chrome_appearance_save_failed, |section| {
                    section.child(
                        div()
                            .text_sm()
                            .text_color(rgb(self.palette.warning))
                            .child(self.text("chrome-appearance-save-failed")),
                    )
                })
                .into_any_element(),
            Section::Tabs => div()
                .flex()
                .flex_col()
                .gap_3()
                .child(self.tab_toggle(
                    "settings-sidebar-toggle",
                    "settings-show-sidebar",
                    "settings-show-sidebar-detail",
                    state.sidebar_open,
                    |shell, _| shell.set_sidebar_open(!shell.sidebar_open()),
                    cx,
                ))
                .child(self.tab_toggle(
                    "settings-new-tabs-first-toggle",
                    "settings-new-tabs-first",
                    "settings-new-tabs-first-detail",
                    state.new_tabs_first,
                    |shell, _| shell.set_new_tabs_first(!shell.new_tabs_first()),
                    cx,
                ))
                .child(self.tab_toggle(
                    "settings-top-tabs-toggle",
                    "settings-top-tabs",
                    "settings-top-tabs-detail",
                    state.top_tabs,
                    |shell, _| shell.toggle_top_tabs(),
                    cx,
                ))
                .child(self.tab_toggle(
                    "settings-automatic-picture-in-picture-toggle",
                    "settings-automatic-picture-in-picture",
                    "settings-automatic-picture-in-picture-detail",
                    state.automatic_picture_in_picture,
                    |shell, _| {
                        shell
                            .set_automatic_picture_in_picture(!shell.automatic_picture_in_picture())
                    },
                    cx,
                ))
                .when(state.picture_in_picture_setting_save_failed, |section| {
                    section.child(
                        div()
                            .text_sm()
                            .text_color(rgb(self.palette.warning))
                            .child(self.text("picture-in-picture-setting-save-failed")),
                    )
                })
                .when(state.tab_layout_save_failed, |section| {
                    section.child(
                        div()
                            .text_sm()
                            .text_color(rgb(self.palette.warning))
                            .child(self.text("tab-layout-save-failed")),
                    )
                })
                .when(state.tab_order_save_failed, |section| {
                    section.child(
                        div()
                            .text_sm()
                            .text_color(rgb(self.palette.warning))
                            .child(self.text("tab-order-save-failed")),
                    )
                })
                .when(state.tab_suspension_available, |section| {
                    section.child(self.tab_toggle(
                        "settings-tab-suspension-toggle",
                        "settings-tab-suspension",
                        "settings-tab-suspension-detail",
                        state.tab_suspension,
                        |shell, _| shell.set_tab_suspension(!shell.tab_suspension_enabled()),
                        cx,
                    ))
                })
                .when(state.tab_suspension_save_failed, |section| {
                    section.child(
                        div()
                            .text_sm()
                            .text_color(rgb(self.palette.warning))
                            .child(self.text("tab-suspension-save-failed")),
                    )
                })
                .child(self.card("settings-session", "settings-session-detail"))
                .child(self.value_row("settings-open-tabs", state.tab_count.to_string()))
                .into_any_element(),
            Section::Spaces => self.spaces_content(state, cx).into_any_element(),
            Section::Privacy => self.privacy_content(state, cx).into_any_element(),
            Section::Permissions => self.permissions_content(state, cx).into_any_element(),
            Section::Shortcuts => div()
                .flex()
                .flex_col()
                .gap_1()
                .child(self.value_row("settings-shortcut-settings", "⌘ ,".into()))
                .child(self.value_row("settings-shortcut-address", "⌘ L".into()))
                .child(self.value_row("toggle-focus-mode", "⌘ ⇧ F".into()))
                .child(self.value_row("settings-shortcut-address-tab-match", "⌃ ↵".into()))
                .child(self.value_row("toolbar-back", "⌘ [".into()))
                .child(self.value_row("toolbar-forward", "⌘ ]".into()))
                .child(self.value_row("toolbar-reload", "⌘ R".into()))
                .child(self.value_row("zoom-in", "⌘ +".into()))
                .child(self.value_row("zoom-out", "⌘ −".into()))
                .child(self.value_row("zoom-reset", "⌘ 0".into()))
                .child(self.value_row("address-tab-search", "⌘ ⇧ A".into()))
                .child(self.value_row("menu-copy-page-url", "⌘ ⇧ C".into()))
                .child(self.value_row("menu-copy-page-markdown", "⌘ ⌥ ⇧ C".into()))
                .child(self.value_row("toggle-tab-pin", "⌘ ⇧ D".into()))
                .child(self.value_row("return-to-pinned-address", "⌘ ⌥ R".into()))
                .child(self.value_row("settings-shortcut-new-tab", "⌘ T".into()))
                .child(self.value_row("settings-shortcut-close-tab", "⌘ W".into()))
                .child(self.value_row("menu-toggle-tab-mute", "⌘ ⇧ M".into()))
                .child(self.value_row("menu-terminal-view", "⌘ ⌥ T".into()))
                .child(self.value_row("menu-terminal-text", "⌘ ⌥ ⇧ T".into()))
                .child(self.value_row("settings-shortcut-close-empty-tab", "Esc".into()))
                .child(self.value_row("settings-shortcut-reopen-tab", "⌘ ⇧ T".into()))
                .child(self.value_row("settings-shortcut-switch-tab", "⌃ Tab / ⌃ ⇧ Tab".into()))
                .child(self.value_row("settings-shortcut-tab-number", "⌘ 1–9".into()))
                .child(self.value_row("menu-move-tab-up", "⌘ ⌥ ↑".into()))
                .child(self.value_row("menu-move-tab-down", "⌘ ⌥ ↓".into()))
                .child(self.value_row("settings-shortcut-history", "⌘ Y".into()))
                .child(self.value_row("settings-shortcut-tab-history", "⇧ ⌘ Y".into()))
                .child(self.value_row("settings-shortcut-new-space", "⌘ ⌥ N".into()))
                .child(self.value_row("new-private-space", "⌘ ⇧ N".into()))
                .child(self.value_row("settings-shortcut-switch-space", "⌘ ⌥ ← / →".into()))
                .into_any_element(),
            Section::About => div()
                .flex()
                .flex_col()
                .gap_3()
                .child(self.card("settings-about-watra", "settings-about-detail"))
                .child(
                    self.value_row(
                        "settings-version",
                        option_env!("WATRA_VERSION")
                            .unwrap_or(env!("CARGO_PKG_VERSION"))
                            .into(),
                    ),
                )
                .child(self.value_row("settings-platform", std::env::consts::OS.into()))
                .into_any_element(),
        }
    }

    fn prompt_for_space_appearance(
        &self,
        space: &str,
        current: &str,
        (title, detail): (&str, &str),
        apply: fn(&mut BrowserShell, &str, &str),
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let space = space.to_owned();
        let browser = self.browser_window;
        let app = cx.to_async();
        let executor = cx.foreground_executor().clone();
        crate::platform::macos::text_prompt::show(
            window,
            &self.text(title),
            current,
            Some(&self.text(detail)),
            &self.text("space-rename-save"),
            &self.text("space-cancel"),
            move |value| {
                let mut app = app.clone();
                let space = space.clone();
                executor
                    .spawn(async move {
                        let _ = browser.update(&mut app, |shell, _, cx| {
                            apply(shell, &space, &value);
                            cx.notify();
                        });
                    })
                    .detach();
            },
        );
    }

    fn spaces_content(&self, state: &BrowserSettingsState, cx: &mut Context<Self>) -> Div {
        let browser_window = self.browser_window;
        let mut icons = div().flex().flex_wrap().items_center().gap_2();
        for icon in SpaceIcon::ALL {
            let space_id = state.active_space_id.clone();
            let selected = state.appearance.custom_icon.is_none() && icon == state.appearance.icon;
            icons = icons.child(
                div()
                    .id(ElementId::Name(format!("settings-icon-{icon:?}").into()))
                    .size(px(42.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(8.))
                    .cursor_pointer()
                    .text_size(px(20.))
                    .when(selected, |button| button.bg(rgb(self.palette.selected)))
                    .when(!selected, |button| {
                        button.hover(|style| style.bg(rgb(self.palette.control_hover)))
                    })
                    .on_click(cx.listener(move |_, _, _, cx| {
                        let _ = browser_window.update(cx, |shell, _, cx| {
                            shell.set_space_icon(&space_id, icon);
                            cx.notify();
                        });
                        cx.notify();
                    }))
                    .child(icon.glyph()),
            );
        }

        let space_id = state.active_space_id.clone();
        let customized = state.appearance.custom_icon.is_some();
        let current = state.appearance.icon_glyph();
        let icons = icons.child(
            div()
                .id("settings-custom-space-icon")
                .h(px(42.))
                .px_3()
                .flex()
                .items_center()
                .gap_2()
                .rounded(px(8.))
                .cursor_pointer()
                .bg(rgb(if customized {
                    self.palette.selected
                } else {
                    self.palette.control
                }))
                .hover(|style| style.bg(rgb(self.palette.control_hover)))
                .when(customized, |button| {
                    button.child(div().text_size(px(20.)).child(current.clone()))
                })
                .child(self.text("space-custom-icon"))
                .on_click(cx.listener(move |view, _, window, cx| {
                    view.prompt_for_space_appearance(
                        &space_id,
                        if customized { &current } else { "" },
                        ("space-custom-icon", "space-custom-icon-detail"),
                        BrowserShell::set_custom_space_icon,
                        window,
                        cx,
                    );
                })),
        );

        let mut colors = div().flex().flex_wrap().gap_2();
        for theme in SpaceTheme::ALL {
            let space_id = state.active_space_id.clone();
            colors = colors.child(
                div()
                    .id(ElementId::Name(format!("settings-theme-{theme:?}").into()))
                    .size(px(30.))
                    .rounded_full()
                    .bg(rgb(theme.accent()))
                    .cursor_pointer()
                    .when(
                        theme == state.appearance.theme
                            && state.appearance.custom_background.is_none(),
                        |button| button.border_2().border_color(rgb(self.palette.text)),
                    )
                    .on_click(cx.listener(move |_, _, _, cx| {
                        let _ = browser_window.update(cx, |shell, _, cx| {
                            shell.set_space_theme(&space_id, theme);
                            cx.notify();
                        });
                        cx.notify();
                    })),
            );
        }

        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(self.card("settings-spaces-info", "settings-spaces-detail"))
            .child(self.value_row("settings-active-space", state.active_space_name.clone()))
            .child(self.value_row("settings-space-count", state.space_count.to_string()))
            .when(state.appearance_save_failed, |section| {
                section.child(
                    div()
                        .text_sm()
                        .text_color(rgb(self.palette.muted))
                        .child(self.text("space-appearance-save-failed")),
                )
            })
            .child(
                div()
                    .mt_3()
                    .font_weight(FontWeight::MEDIUM)
                    .child(self.text("space-icon")),
            )
            .child(icons)
            .when(state.icon_invalid, |section| {
                section.child(
                    div()
                        .text_sm()
                        .text_color(rgb(0xffb7a9))
                        .child(self.text("space-icon-invalid")),
                )
            })
            .child(
                div()
                    .mt_3()
                    .font_weight(FontWeight::MEDIUM)
                    .child(self.text("space-color")),
            )
            .child(colors)
            .child(self.background_control(state, cx))
            .when(state.background_invalid, |section| {
                section.child(
                    div()
                        .text_sm()
                        .text_color(rgb(0xffb7a9))
                        .child(self.text("space-background-invalid")),
                )
            })
            .child(self.accent_controls(state, cx))
            .when(state.accent_invalid, |section| {
                section.child(
                    div()
                        .text_sm()
                        .text_color(rgb(self.palette.warning))
                        .child(self.text("space-accent-invalid")),
                )
            })
    }

    fn background_control(&self, state: &BrowserSettingsState, cx: &mut Context<Self>) -> Div {
        let space = state.active_space_id.clone();
        let current = state.appearance.background_hex();
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(color_swatch(
                self.palette,
                state.appearance.background(),
                current.clone(),
            ))
            .child(
                appearance_button(self.palette, "settings-custom-background")
                    .child(self.text("space-custom-background"))
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.prompt_for_space_appearance(
                            &space,
                            &current,
                            ("space-custom-background", "space-custom-background-detail"),
                            BrowserShell::set_space_background,
                            window,
                            cx,
                        );
                    })),
            )
    }

    fn accent_controls(&self, state: &BrowserSettingsState, cx: &mut Context<Self>) -> Div {
        let browser = self.browser_window;
        let current = state.appearance.accent_hex();
        let space = state.active_space_id.clone();
        let reset_space = space.clone();
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(color_swatch(
                self.palette,
                state.appearance.accent(),
                current.clone(),
            ))
            .child(
                appearance_button(self.palette, "settings-custom-accent")
                    .child(self.text("space-custom-accent"))
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.prompt_for_space_appearance(
                            &space,
                            &current,
                            ("space-custom-accent", "space-custom-accent-detail"),
                            |shell, space, value| shell.set_space_accent(space, Some(value)),
                            window,
                            cx,
                        );
                    })),
            )
            .when(state.appearance.custom_accent.is_some(), |row| {
                row.child(
                    appearance_button(self.palette, "settings-reset-accent")
                        .child(self.text("space-reset-accent"))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            let _ = browser.update(cx, |shell, _, cx| {
                                shell.set_space_accent(&reset_space, None);
                                cx.notify();
                            });
                        })),
                )
            })
    }
}

fn color_swatch(palette: ChromePalette, color: u32, label: String) -> Div {
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(
            div()
                .size(px(18.))
                .rounded_full()
                .border_1()
                .border_color(rgb(palette.border))
                .bg(rgb(color)),
        )
        .child(div().text_sm().child(label))
}

fn appearance_button(palette: ChromePalette, id: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .px_3()
        .py_2()
        .rounded_md()
        .cursor_pointer()
        .bg(rgb(palette.control))
        .hover(|style| style.bg(rgb(palette.control_hover)))
}

impl Render for SettingsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.browser_state(cx);
        self.palette = state.palette;
        div()
            .size_full()
            .flex()
            .bg(rgb(self.palette.background))
            .text_color(rgb(self.palette.text))
            .text_size(px(14.))
            .child(self.navigation(cx))
            .child(
                div()
                    .id("settings-content")
                    .flex_1()
                    .min_w(px(0.))
                    .h_full()
                    .overflow_y_scroll()
                    .px_6()
                    .pt(px(47.))
                    .pb_6()
                    .child(
                        div()
                            .mb_5()
                            .text_size(px(23.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(self.text(self.section.key())),
                    )
                    .child(self.content(&state, cx)),
            )
    }
}
