use crate::address_layout::HorizontalBounds;
use serde::{Deserialize, Serialize};

pub(crate) const DIVIDER_WIDTH: f32 = 10.;
const MIN_PANE_WIDTH: f32 = 140.;
const MIN_SHARE: u8 = 20;
const MAX_SHARE: u8 = 80;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SplitView {
    pub(crate) left: u64,
    pub(crate) right: u64,
    left_share: u8,
}

impl SplitView {
    pub(crate) fn new(left: u64, right: u64) -> Self {
        Self {
            left,
            right,
            left_share: 50,
        }
    }

    pub(crate) fn valid(self, active: u64, contains: impl Fn(u64) -> bool) -> bool {
        self.left != self.right
            && self.other(active).is_some()
            && contains(self.left)
            && contains(self.right)
            && (MIN_SHARE..=MAX_SHARE).contains(&self.left_share)
    }

    pub(crate) fn other(self, tab_id: u64) -> Option<u64> {
        if self.left == tab_id {
            Some(self.right)
        } else if self.right == tab_id {
            Some(self.left)
        } else {
            None
        }
    }

    pub(crate) fn panes(self, page: HorizontalBounds) -> (HorizontalBounds, HorizontalBounds) {
        let usable = (page.width - DIVIDER_WIDTH).max(2.);
        let minimum = MIN_PANE_WIDTH.min(usable / 2.);
        let left = (usable * f32::from(self.left_share) / 100.)
            .round()
            .clamp(minimum, usable - minimum);
        (
            HorizontalBounds {
                left: page.left,
                width: left,
            },
            HorizontalBounds {
                left: page.left + left + DIVIDER_WIDTH,
                width: usable - left,
            },
        )
    }

    pub(crate) fn pane(self, page: HorizontalBounds, tab_id: u64) -> HorizontalBounds {
        if self.other(tab_id).is_none() {
            return page;
        }
        let (left, right) = self.panes(page);
        if tab_id == self.left { left } else { right }
    }

    pub(crate) fn resize(&mut self, page: HorizontalBounds, divider_center: f32) -> bool {
        let usable = (page.width - DIVIDER_WIDTH).max(2.);
        let minimum = MIN_PANE_WIDTH.min(usable / 2.);
        let left =
            (divider_center - page.left - DIVIDER_WIDTH / 2.).clamp(minimum, usable - minimum);
        let share = ((left * 100. / usable).round() as u8).clamp(MIN_SHARE, MAX_SHARE);
        if self.left_share == share {
            return false;
        }
        self.left_share = share;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::{DIVIDER_WIDTH, MIN_PANE_WIDTH, SplitView};
    use crate::address_layout::HorizontalBounds;

    #[test]
    fn split_geometry_preserves_a_native_free_divider_and_minimum_width() {
        let page = HorizontalBounds {
            left: 260.,
            width: 484.,
        };
        let mut split = SplitView::new(1, 2);
        assert!(split.resize(page, 10.));
        let (left, right) = split.panes(page);
        assert!(left.width >= MIN_PANE_WIDTH);
        assert!(right.width >= MIN_PANE_WIDTH);
        assert_eq!(right.left, left.right() + DIVIDER_WIDTH);
        assert_eq!(right.right(), page.right());
        assert_eq!(split.pane(page, 3).width, page.width);
    }
}
