use serde::{Deserialize, Serialize};

/// Shared window geometry for GPUI, the AppKit editor and the native CEF view.
pub(crate) const TOOLBAR_HEIGHT: f32 = 54.;
pub(crate) const TAB_STRIP_HEIGHT: f32 = 39.;
pub(crate) const BOOKMARK_BAR_HEIGHT: f32 = 32.;

pub(crate) fn page_top(top_tabs: bool, bookmark_bar: bool) -> f32 {
    TOOLBAR_HEIGHT
        + if top_tabs { TAB_STRIP_HEIGHT } else { 0. }
        + if bookmark_bar {
            BOOKMARK_BAR_HEIGHT
        } else {
            0.
        }
}

pub(crate) const BAR_HEIGHT: f32 = 30.;
pub(crate) const TOOLBAR_CENTER_Y: f32 = TOOLBAR_HEIGHT / 2.;
pub(crate) const BAR_TOP: f32 = TOOLBAR_CENTER_Y - BAR_HEIGHT / 2.;
pub(crate) const TRAFFIC_LIGHT_LEFT: f32 = 13.;
pub(crate) const TRAFFIC_LIGHT_TOP: f32 = TOOLBAR_CENTER_Y - 7.;
pub(crate) const ADDRESS_ICON_INSET: f32 = 13.;
pub(crate) const ADDRESS_TEXT_INSET: f32 = 34.;
pub(crate) const ADDRESS_FONT_SIZE: f32 = 13.;
pub(crate) const ADDRESS_RESULT_STEP: f32 = 39.;
pub(crate) const PAGE_INSET: f32 = 8.;
pub(crate) const PAGE_RADIUS: f32 = 13.;
pub(crate) const PAGE_FRAME: f32 = 2.;
pub(crate) const TOGGLE_LEFT: f32 = 87.;
pub(crate) const CONTROL_SIZE: f32 = 30.;
pub(crate) const CONTROL_GAP: f32 = 3.;
pub(crate) const CONTROL_STEP: f32 = CONTROL_SIZE + CONTROL_GAP;
pub(crate) const SPACE_SWITCHER_ARROW_WIDTH: f32 = 26.;
pub(crate) const SPACE_SWITCHER_WIDTH: f32 = 2. * SPACE_SWITCHER_ARROW_WIDTH + CONTROL_SIZE;
const TOOLBAR_SECTION_GAP: f32 = 12.;
const NAV_MIN_LEFT: f32 = 128.;
const NAV_LEADING_GAP: f32 = CONTROL_GAP + 10.;

#[derive(Clone, Copy)]
pub(crate) struct HorizontalBounds {
    pub(crate) left: f32,
    pub(crate) width: f32,
}

impl HorizontalBounds {
    pub(crate) fn inset(self, amount: f32) -> Self {
        Self {
            left: self.left + amount,
            width: (self.width - 2. * amount).max(1.),
        }
    }

    pub(crate) fn right(self) -> f32 {
        self.left + self.width
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct ToolbarLayout {
    pub(crate) hide_navigation: bool,
    pub(crate) hide_back: bool,
    pub(crate) hide_forward: bool,
    pub(crate) hide_reload: bool,
    pub(crate) navigation_on_right: bool,
    pub(crate) hide_terminal: bool,
    pub(crate) address_alignment: AddressAlignment,
}

impl ToolbarLayout {
    pub(crate) fn preferred() -> Self {
        Self {
            address_alignment: AddressAlignment::Left,
            ..Self::default()
        }
    }

    fn navigation_width(self) -> Option<f32> {
        let visible = [self.hide_back, self.hide_forward, self.hide_reload]
            .into_iter()
            .filter(|&hidden| !hidden)
            .count();
        (!self.hide_navigation && visible > 0)
            .then_some(visible as f32 * CONTROL_STEP - CONTROL_GAP)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum AddressAlignment {
    Left,
    #[default]
    Center,
    Right,
}

pub(crate) fn page_bounds(viewport_width: f32, sidebar_width: f32) -> HorizontalBounds {
    HorizontalBounds {
        left: sidebar_width + PAGE_INSET,
        width: (viewport_width - sidebar_width - 2. * PAGE_INSET).max(1.),
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ChromeLayout {
    pub(crate) navigation_left: Option<f32>,
    pub(crate) terminal_left: Option<f32>,
    pub(crate) settings_left: f32,
    pub(crate) menu_left: f32,
    pub(crate) space_switcher_left: Option<f32>,
    pub(crate) bar: HorizontalBounds,
    viewport_width: f32,
    address_alignment: AddressAlignment,
}

impl ChromeLayout {
    pub(crate) fn new(
        viewport_width: f32,
        sidebar_width: f32,
        show_space_switcher: bool,
        options: ToolbarLayout,
    ) -> Self {
        let page = page_bounds(viewport_width, sidebar_width);
        let navigation_start = (page.left + PAGE_INSET).max(NAV_MIN_LEFT);
        let menu_left = viewport_width - PAGE_INSET - PAGE_INSET - CONTROL_SIZE;
        let settings_left = menu_left - CONTROL_STEP;
        let terminal_left = (!options.hide_terminal).then_some(settings_left - CONTROL_STEP);
        let right_controls_start = terminal_left.unwrap_or(settings_left);
        let space_switcher_left = show_space_switcher
            .then_some(right_controls_start - TOOLBAR_SECTION_GAP - SPACE_SWITCHER_WIDTH);
        let trailing_start = space_switcher_left.unwrap_or(right_controls_start);
        let navigation_width = options.navigation_width();
        let leading_navigation = navigation_width.filter(|_| !options.navigation_on_right);
        // Left-aligned addresses start at the page edge whenever the sidebar can hold navigation.
        let leading_start = if options.address_alignment == AddressAlignment::Left {
            NAV_MIN_LEFT
        } else {
            navigation_start
        };
        let trailing_navigation = navigation_width
            .filter(|_| options.navigation_on_right)
            .map(|width| trailing_start - TOOLBAR_SECTION_GAP - width);
        let address_start = if options.address_alignment == AddressAlignment::Left {
            page.left.max(NAV_MIN_LEFT)
        } else {
            navigation_start
        };
        let min_left = address_start
            .max(leading_navigation.map_or(0., |width| leading_start + width + NAV_LEADING_GAP));
        let max_right = trailing_navigation.unwrap_or(trailing_start) - TOOLBAR_SECTION_GAP;
        let width = (page.width * 0.54)
            .clamp(240., 520.)
            .min((max_right - min_left).max(1.));
        let max_left = (max_right - width).max(min_left);
        let left = match options.address_alignment {
            AddressAlignment::Left => min_left,
            AddressAlignment::Center => {
                let center = page.left + page.width / 2.;
                (center - width / 2.).clamp(min_left, max_left)
            }
            AddressAlignment::Right => max_left,
        };
        let bar = HorizontalBounds { left, width };
        Self {
            navigation_left: leading_navigation
                .map(|_| leading_start)
                .or(trailing_navigation),
            terminal_left,
            settings_left,
            menu_left,
            space_switcher_left,
            bar,
            viewport_width,
            address_alignment: options.address_alignment,
        }
    }

    pub(crate) fn editor(self, progress: f32, extra_rows: usize) -> EditorBounds {
        let expanded_width = (self.bar.width + 104.)
            .max(420.)
            .min(self.viewport_width - 2. * PAGE_INSET);
        let extra_width = expanded_width - self.bar.width;
        let expanded_left = match self.address_alignment {
            AddressAlignment::Left => self.bar.left,
            AddressAlignment::Center => self.bar.left - extra_width / 2.,
            AddressAlignment::Right => self.bar.left - extra_width,
        }
        .clamp(
            PAGE_INSET,
            self.viewport_width - PAGE_INSET - expanded_width,
        );
        EditorBounds {
            horizontal: HorizontalBounds {
                left: self.bar.left + (expanded_left - self.bar.left) * progress,
                width: self.bar.width + extra_width * progress,
            },
            top: BAR_TOP,
            height: BAR_HEIGHT + (70. + ADDRESS_RESULT_STEP * extra_rows as f32) * progress,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct EditorBounds {
    pub(crate) horizontal: HorizontalBounds,
    pub(crate) top: f32,
    pub(crate) height: f32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_top_stacks_the_visible_tab_and_bookmark_bars() {
        assert_eq!(page_top(false, false), 54.);
        assert_eq!(page_top(true, false), 93.);
        assert_eq!(page_top(false, true), 86.);
        assert_eq!(page_top(true, true), 125.);
    }

    #[test]
    fn toolbar_controls_do_not_overlap_at_supported_window_and_sidebar_sizes() {
        for viewport in [760., 1100., 1800.] {
            for sidebar in [0., 42., 240., 360.] {
                let layout = ChromeLayout::new(viewport, sidebar, false, ToolbarLayout::default());
                assert!(layout.bar.left > layout.navigation_left.unwrap() + 3. * CONTROL_STEP);
                assert!(layout.bar.right() < layout.terminal_left.unwrap());
                assert!(layout.terminal_left.unwrap() + CONTROL_SIZE < layout.settings_left);
                assert!(layout.settings_left + CONTROL_SIZE < layout.menu_left);
                assert_eq!(page_bounds(viewport, sidebar).left, sidebar + PAGE_INSET);
                assert_eq!(
                    page_bounds(viewport, sidebar).right(),
                    viewport - PAGE_INSET
                );
            }
        }
    }

    #[test]
    fn the_space_switcher_fits_between_the_address_and_terminal_controls() {
        for viewport in [760., 1100., 1800.] {
            for sidebar in [0., 42., 240., 360.] {
                let layout = ChromeLayout::new(viewport, sidebar, true, ToolbarLayout::default());
                let left = layout.space_switcher_left.unwrap();
                assert!(layout.bar.left > layout.navigation_left.unwrap() + 3. * CONTROL_STEP);
                assert!(layout.bar.right() < left);
                assert!(left + SPACE_SWITCHER_WIDTH < layout.terminal_left.unwrap());
                assert_eq!(page_bounds(viewport, sidebar).left, sidebar + PAGE_INSET);
            }
        }
    }

    #[test]
    fn hidden_controls_release_address_space_without_moving_the_page() {
        let default = ChromeLayout::new(760., 360., true, ToolbarLayout::default());
        let layout = ChromeLayout::new(
            760.,
            360.,
            true,
            ToolbarLayout {
                hide_navigation: true,
                hide_terminal: true,
                ..ToolbarLayout::default()
            },
        );
        assert!(layout.navigation_left.is_none());
        assert!(layout.terminal_left.is_none());
        assert_eq!(layout.menu_left, default.menu_left);
        assert_eq!(
            layout.space_switcher_left.unwrap() - default.space_switcher_left.unwrap(),
            CONTROL_STEP
        );
        assert!(layout.bar.width > default.bar.width);
        assert!(layout.bar.right() < layout.space_switcher_left.unwrap());
        assert_eq!(layout.editor(0., 0).horizontal.left, layout.bar.left);
        assert_eq!(layout.editor(0., 0).horizontal.width, layout.bar.width);
    }

    #[test]
    fn address_alignment_moves_the_bar_and_keeps_the_editor_anchored() {
        let layout = |address_alignment| {
            ChromeLayout::new(
                1800.,
                240.,
                false,
                ToolbarLayout {
                    address_alignment,
                    ..ToolbarLayout::default()
                },
            )
        };
        let left = layout(AddressAlignment::Left);
        let center = layout(AddressAlignment::Center);
        let right = layout(AddressAlignment::Right);
        assert!(left.bar.left < center.bar.left);
        assert!(center.bar.left < right.bar.left);
        assert_eq!(left.bar.width, center.bar.width);
        assert_eq!(right.bar.width, center.bar.width);
        assert_eq!(left.editor(1., 0).horizontal.left, left.bar.left);
        assert_eq!(right.editor(1., 0).horizontal.right(), right.bar.right());
    }

    #[test]
    fn address_and_navigation_fit_beside_visible_controls() {
        let visibility = [(false, false), (false, true), (true, false), (true, true)];
        let alignments = [
            AddressAlignment::Left,
            AddressAlignment::Center,
            AddressAlignment::Right,
        ];
        for (viewport, sidebar) in [(760., 0.), (760., 360.), (1100., 42.), (1800., 240.)] {
            for (show_switcher, hide_terminal) in visibility {
                for (navigation_on_right, hide_navigation) in visibility {
                    for address_alignment in alignments {
                        let layout = ChromeLayout::new(
                            viewport,
                            sidebar,
                            show_switcher,
                            ToolbarLayout {
                                address_alignment,
                                hide_navigation,
                                navigation_on_right,
                                hide_terminal,
                                ..ToolbarLayout::default()
                            },
                        );
                        let trailing = layout
                            .space_switcher_left
                            .or(layout.terminal_left)
                            .unwrap_or(layout.settings_left);
                        assert_eq!(layout.navigation_left.is_none(), hide_navigation);
                        assert!(layout.bar.right() < trailing);
                        if let Some(nav) = layout.navigation_left {
                            if navigation_on_right {
                                assert!(layout.bar.right() < nav);
                                assert!(nav + 3. * CONTROL_SIZE + 2. * CONTROL_GAP < trailing);
                            } else {
                                assert!(
                                    nav + 3. * CONTROL_SIZE + 2. * CONTROL_GAP < layout.bar.left
                                );
                            }
                        }
                        let expanded = layout.editor(1., 0).horizontal;
                        assert!(expanded.left >= PAGE_INSET);
                        assert!(expanded.right() <= viewport - PAGE_INSET);
                    }
                }
            }
        }
    }

    #[test]
    fn left_aligned_address_lines_up_with_the_page_when_navigation_fits_in_the_sidebar() {
        let options = ToolbarLayout::preferred();
        let sidebar = 240.;
        let viewport = 1100.;
        let layout = ChromeLayout::new(viewport, sidebar, false, options);
        assert_eq!(layout.bar.left, page_bounds(viewport, sidebar).left);
        assert!(layout.navigation_left.unwrap() + 3. * CONTROL_STEP < layout.bar.left);

        let collapsed = ChromeLayout::new(viewport, 0., true, options);
        assert!(collapsed.navigation_left.unwrap() + 3. * CONTROL_STEP < collapsed.bar.left);
        assert!(collapsed.bar.right() < collapsed.space_switcher_left.unwrap());
    }

    #[test]
    fn individual_navigation_buttons_release_only_their_own_space() {
        for navigation_on_right in [false, true] {
            let layout = |hide_back, hide_forward, hide_reload| {
                ChromeLayout::new(
                    760.,
                    360.,
                    true,
                    ToolbarLayout {
                        navigation_on_right,
                        hide_back,
                        hide_forward,
                        hide_reload,
                        ..ToolbarLayout::default()
                    },
                )
            };
            let all = layout(false, false, false);
            let one = layout(true, false, true);
            let none = layout(true, true, true);
            assert_eq!(one.bar.width - all.bar.width, 2. * CONTROL_STEP);
            assert!(none.bar.width > one.bar.width);
            assert!(none.navigation_left.is_none());
            assert_eq!(one.editor(0., 0).horizontal.left, one.bar.left);
            assert_eq!(one.editor(0., 0).horizontal.width, one.bar.width);
        }
    }

    #[test]
    fn editor_expands_from_the_bar_without_leaving_the_window() {
        let layout = ChromeLayout::new(760., 360., false, ToolbarLayout::default());
        assert_eq!(layout.editor(0., 0).horizontal.left, layout.bar.left);
        assert_eq!(layout.editor(0., 0).horizontal.width, layout.bar.width);
        let expanded = layout.editor(1., 0);
        assert!(expanded.horizontal.width > layout.bar.width);
        assert!(expanded.horizontal.right() <= 760. - PAGE_INSET);
        assert_eq!(expanded.top, BAR_TOP);
        assert_eq!(expanded.height, 100.);
        assert_eq!(
            layout.editor(1., 3).height,
            expanded.height + 3. * ADDRESS_RESULT_STEP
        );
    }
}
