use super::{BrowserShell, BrowserTab, chrome};
use crate::platform::macos::native_tab_switcher::SwitcherKey;
use gpui::{prelude::*, *};
use std::cmp::Reverse;

const RECENT_TAB_LIMIT: usize = 6;

pub(super) struct TabSwitcher {
    candidates: Vec<u64>,
    selection: usize,
    return_page_focus: bool,
}

impl TabSwitcher {
    fn cycle(&mut self, forward: bool) {
        let len = self.candidates.len();
        self.selection = if forward {
            (self.selection + 1) % len
        } else {
            (self.selection + len - 1) % len
        };
    }
}

fn recent_tabs(tabs: &[BrowserTab], active_tab: u64) -> Vec<u64> {
    let mut candidates: Vec<_> = tabs.iter().collect();
    candidates.sort_by_key(|tab| Reverse((tab.id == active_tab, tab.last_active)));
    candidates
        .into_iter()
        .take(RECENT_TAB_LIMIT)
        .map(|tab| tab.id)
        .collect()
}

impl BrowserShell {
    pub(super) fn handle_switcher_key(&mut self, key: SwitcherKey, window: &Window) -> bool {
        match key {
            SwitcherKey::Cycle { forward } => {
                if self.tab_switcher.is_none() {
                    let candidates = recent_tabs(&self.tabs, self.active_tab);
                    if candidates.len() < 2 {
                        return false;
                    }
                    self.dismiss_peek();
                    self.dismiss_address_editor();
                    let return_page_focus = self.renderer.hide_tab_for_switcher();
                    self.tab_switcher = Some(TabSwitcher {
                        candidates,
                        selection: 0,
                        return_page_focus,
                    });
                }
                if let Some(switcher) = &mut self.tab_switcher {
                    switcher.cycle(forward);
                }
                true
            }
            SwitcherKey::Confirm => {
                let selected = self
                    .tab_switcher
                    .as_ref()
                    .map(|switcher| switcher.candidates[switcher.selection]);
                self.finish_tab_switcher(selected, window)
            }
            SwitcherKey::Cancel => self.dismiss_tab_switcher(),
        }
    }

    fn finish_tab_switcher(&mut self, selected: Option<u64>, window: &Window) -> bool {
        let Some(switcher) = self.tab_switcher.take() else {
            return false;
        };
        self.show_active_tab();
        if let Some(tab_id) = selected {
            self.activate_tab(tab_id, window);
        }
        if switcher.return_page_focus {
            self.renderer.restore_tab_focus();
        }
        true
    }

    pub(super) fn dismiss_tab_switcher(&mut self) -> bool {
        let Some(switcher) = self.tab_switcher.take() else {
            return false;
        };
        self.show_active_tab();
        if switcher.return_page_focus {
            self.renderer.restore_tab_focus();
        }
        true
    }
}

pub(super) fn render(
    shell: &BrowserShell,
    cx: &mut Context<BrowserShell>,
) -> Option<Stateful<Div>> {
    let palette = shell.chrome();
    let switcher = shell.tab_switcher.as_ref()?;
    let items = switcher
        .candidates
        .iter()
        .enumerate()
        .filter_map(|(index, id)| {
            let tab = shell.tabs.iter().find(|tab| tab.id == *id)?;
            let selected = switcher.selection == index;
            let id = tab.id;
            let icon = shell.favicons.borrow().get(&id).cloned();
            let accent = rgb(shell.chrome_accent());
            Some(
                div()
                    .id(ElementId::Name(format!("recent-tab-{id}").into()))
                    .h(px(38.))
                    .flex_shrink_0()
                    .px_2()
                    .rounded_md()
                    .flex()
                    .gap_2()
                    .items_center()
                    .hover(|style| style.bg(rgba(palette.hover)))
                    .when(selected, |row| {
                        row.bg(chrome::tint(shell.appearance.accent(), 0.26))
                    })
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |shell, _, window, cx| {
                            cx.stop_propagation();
                            if shell.finish_tab_switcher(Some(id), window) {
                                cx.notify();
                            }
                        }),
                    )
                    .child(match icon {
                        Some(icon) => img(icon).size(px(16.)).into_any_element(),
                        None => chrome::icon(chrome::Icon::Tab, accent).into_any_element(),
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(tab.title.clone()),
                    ),
            )
        })
        .collect::<Vec<_>>();
    Some(
        div()
            .id("tab-switcher")
            .flex_1()
            .h_full()
            .min_w_0()
            .px_4()
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|shell, _, _, cx| {
                    if shell.dismiss_tab_switcher() {
                        cx.notify();
                    }
                }),
            )
            .child(
                div()
                    .id("recent-tab-list")
                    .w_full()
                    .max_w(px(440.))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .rounded_lg()
                    .border_1()
                    .border_color(rgba(palette.line))
                    .bg(shell.menu_background(shell.chrome_background()))
                    .shadow_lg()
                    .p_3()
                    .text_sm()
                    .child(
                        div()
                            .px_2()
                            .py_1()
                            .font_weight(FontWeight::MEDIUM)
                            .child(shell.localization.text("recent-tabs")),
                    )
                    .children(items)
                    .child(
                        div()
                            .px_2()
                            .pt_1()
                            .text_xs()
                            .text_color(rgb(palette.muted))
                            .child(shell.localization.text("recent-tabs-controls")),
                    ),
            ),
    )
}

#[cfg(test)]
mod tests {
    use super::{TabSwitcher, recent_tabs};
    use crate::{browser_shell::BrowserTab, session_store::SavedSession};
    use std::time::{Duration, Instant};

    #[test]
    fn switches_from_the_active_tab_in_recent_order_and_wraps() {
        let saved = SavedSession::fresh();
        let mut sample = saved.active_space().tabs[0].clone();
        let mut tabs = [2, 1, 3, 4].map(|id| {
            sample.runtime_id = id;
            BrowserTab::from(&sample)
        });
        let now = Instant::now();
        tabs[0].last_active = Some(now - Duration::from_secs(2));
        tabs[3].last_active = Some(now);
        let candidates = recent_tabs(&tabs, 1);
        assert_eq!(candidates, [1, 4, 2, 3]);
        let mut switcher = TabSwitcher {
            candidates,
            selection: 0,
            return_page_focus: false,
        };
        switcher.cycle(true);
        assert_eq!(switcher.candidates[switcher.selection], 4);
        switcher.cycle(false);
        switcher.cycle(false);
        assert_eq!(switcher.candidates[switcher.selection], 3);
    }
}
