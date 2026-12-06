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

pub(crate) const BAR_TOP: f32 = 12.;
pub(crate) const BAR_HEIGHT: f32 = 30.;
pub(crate) const ADDRESS_ICON_INSET: f32 = 13.;
pub(crate) const ADDRESS_TEXT_INSET: f32 = 34.;
pub(crate) const ADDRESS_FONT_SIZE: f32 = 13.;
pub(crate) const ADDRESS_RESULT_STEP: f32 = 39.;
pub(crate) const PAGE_INSET: f32 = 8.;
pub(crate) const PAGE_RADIUS: f32 = 12.;
pub(crate) const TOGGLE_LEFT: f32 = 87.;
pub(crate) const CONTROL_SIZE: f32 = 30.;
pub(crate) const CONTROL_GAP: f32 = 3.;
pub(crate) const CONTROL_STEP: f32 = CONTROL_SIZE + CONTROL_GAP;
pub(crate) const SPACE_SWITCHER_ARROW_WIDTH: f32 = 26.;
pub(crate) const SPACE_SWITCHER_WIDTH: f32 = 2. * SPACE_SWITCHER_ARROW_WIDTH + CONTROL_SIZE;
const TOOLBAR_SECTION_GAP: f32 = 12.;
const NAV_MIN_LEFT: f32 = 128.;

#[derive(Clone, Copy)]
pub(crate) struct HorizontalBounds {
    pub(crate) left: f32,
    pub(crate) width: f32,
}

impl HorizontalBounds {
    pub(crate) fn right(self) -> f32 {
        self.left + self.width
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ChromeLayout {
    pub(crate) navigation_left: f32,
    pub(crate) terminal_left: f32,
    pub(crate) menu_left: f32,
    pub(crate) space_switcher_left: Option<f32>,
    pub(crate) bar: HorizontalBounds,
    pub(crate) page: HorizontalBounds,
    viewport_width: f32,
}

impl ChromeLayout {
    pub(crate) fn new(viewport_width: f32, sidebar_width: f32, show_space_switcher: bool) -> Self {
        let page = HorizontalBounds {
            left: sidebar_width + PAGE_INSET,
            width: (viewport_width - sidebar_width - 2. * PAGE_INSET).max(1.),
        };
        let navigation_left = (page.left + PAGE_INSET).max(NAV_MIN_LEFT);
        let menu_left = viewport_width - PAGE_INSET - PAGE_INSET - CONTROL_SIZE;
        let terminal_left = menu_left - CONTROL_STEP;
        let space_switcher_left = show_space_switcher
            .then_some(terminal_left - TOOLBAR_SECTION_GAP - SPACE_SWITCHER_WIDTH);
        let min_left = navigation_left + 3. * CONTROL_STEP + 10.;
        let max_right = space_switcher_left.unwrap_or(terminal_left) - TOOLBAR_SECTION_GAP;
        let width = (page.width * 0.54)
            .clamp(240., 520.)
            .min((max_right - min_left).max(1.));
        let center = page.left + page.width / 2.;
        let bar = HorizontalBounds {
            left: (center - width / 2.).clamp(min_left, (max_right - width).max(min_left)),
            width,
        };
        Self {
            navigation_left,
            terminal_left,
            menu_left,
            space_switcher_left,
            bar,
            page,
            viewport_width,
        }
    }

    pub(crate) fn editor(self, progress: f32, extra_rows: usize) -> EditorBounds {
        let expanded_width = (self.bar.width + 104.)
            .max(420.)
            .min(self.viewport_width - 2. * PAGE_INSET);
        let center = self.bar.left + self.bar.width / 2.;
        let expanded_left = (center - expanded_width / 2.).clamp(
            PAGE_INSET,
            self.viewport_width - PAGE_INSET - expanded_width,
        );
        EditorBounds {
            horizontal: HorizontalBounds {
                left: self.bar.left + (expanded_left - self.bar.left) * progress,
                width: self.bar.width + (expanded_width - self.bar.width) * progress,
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
                let layout = ChromeLayout::new(viewport, sidebar, false);
                assert!(layout.bar.left > layout.navigation_left + 3. * CONTROL_STEP);
                assert!(layout.bar.right() < layout.terminal_left);
                assert!(layout.terminal_left + CONTROL_SIZE < layout.menu_left);
                assert_eq!(layout.page.left, sidebar + PAGE_INSET);
                assert_eq!(layout.page.right(), viewport - PAGE_INSET);
            }
        }
    }

    #[test]
    fn the_space_switcher_fits_between_the_address_and_terminal_controls() {
        for viewport in [760., 1100., 1800.] {
            for sidebar in [0., 42., 240., 360.] {
                let layout = ChromeLayout::new(viewport, sidebar, true);
                let left = layout.space_switcher_left.unwrap();
                assert!(layout.bar.left > layout.navigation_left + 3. * CONTROL_STEP);
                assert!(layout.bar.right() < left);
                assert!(left + SPACE_SWITCHER_WIDTH < layout.terminal_left);
                assert_eq!(layout.page.left, sidebar + PAGE_INSET);
            }
        }
    }

    #[test]
    fn editor_expands_from_the_bar_without_leaving_the_window() {
        let layout = ChromeLayout::new(760., 360., false);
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
