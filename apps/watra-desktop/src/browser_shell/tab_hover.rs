use super::{BrowserShell, BrowserTab};
use crate::platform::macos::tab_hover_panel::TabHoverPanel;
use gpui::{prelude::*, *};
use objc2::rc::Retained;
use objc2_app_kit::NSWindow;
use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

#[derive(Clone, PartialEq, Eq)]
pub(super) enum Target {
    Tab(u64),
    Group(String),
}

pub(super) fn attach(
    row: Stateful<Div>,
    shell: &BrowserShell,
    target: Target,
    cx: &mut Context<BrowserShell>,
) -> Stateful<Div> {
    let area = Rc::new(Cell::new(Bounds::default()));
    let measured_area = area.clone();
    let space = shell.space_id.clone();
    let top_tabs = shell.top_tabs;
    row.child(
        canvas(
            move |bounds, window, _| {
                measured_area.set(bounds.intersect(&window.content_mask().bounds));
            },
            |_, _, _, _| {},
        )
        .absolute()
        .left_0()
        .top_0()
        .size_full(),
    )
    .on_scroll_wheel(cx.listener(|shell, _, _, _| shell.tab_hover.clear()))
    .on_hover(cx.listener(move |shell, entered: &bool, _, _| {
        if *entered && shell.space_id == space {
            shell
                .tab_hover
                .enter(space.clone(), target.clone(), area.clone(), top_tabs);
        } else {
            shell.tab_hover.leave(&space, &target);
        }
    }))
}

impl BrowserShell {
    pub(super) fn hover_preview_lines(&self, target: &Target) -> Option<Vec<String>> {
        match target {
            Target::Tab(id) => {
                let tab = self.tabs.iter().find(|tab| tab.id == *id)?;
                let mut lines = vec![self.hover_title(tab)];
                if let Some(host) = self
                    .page_url_for_tab(tab)
                    .and_then(|url| url::Url::parse(&url).ok())
                    .and_then(|url| url.host_str().map(str::to_owned))
                    .filter(|host| host != &lines[0])
                {
                    lines.push(host);
                }
                if !self.top_tabs && tab.pinned_url.is_some() {
                    let hint = if tab.id == self.active_tab
                        && self.pinned_address_to_restore().is_some()
                    {
                        "return-to-pinned-address"
                    } else {
                        "unpin-tab-hint"
                    };
                    lines.push(self.localization.text(hint));
                }
                Some(lines)
            }
            Target::Group(id) => {
                let group = self.tab_groups.iter().find(|group| &group.id == id)?;
                let mut lines = vec![group.name.clone()];
                let mut members = self
                    .tabs
                    .iter()
                    .filter(|tab| tab.group_id.as_ref() == Some(id));
                lines.extend(members.by_ref().take(6).map(|tab| self.hover_title(tab)));
                if members.next().is_some() {
                    lines.push("…".into());
                }
                Some(lines)
            }
        }
    }

    fn hover_title(&self, tab: &BrowserTab) -> String {
        if tab.title.trim().is_empty() {
            self.localization.text("new-tab")
        } else {
            tab.title.clone()
        }
    }
}

#[derive(Default)]
pub(super) struct Hover {
    request: Option<Request>,
    panel: Option<TabHoverPanel>,
}

struct Request {
    space: String,
    target: Target,
    area: Rc<Cell<Bounds<Pixels>>>,
    entered_at: Instant,
    top_tabs: bool,
}

impl Hover {
    fn enter(
        &mut self,
        space: String,
        target: Target,
        area: Rc<Cell<Bounds<Pixels>>>,
        top_tabs: bool,
    ) {
        self.panel = None;
        self.request = Some(Request {
            space,
            target,
            area,
            entered_at: Instant::now(),
            top_tabs,
        });
    }

    fn leave(&mut self, space: &str, target: &Target) {
        if self
            .request
            .as_ref()
            .is_some_and(|request| request.space == space && &request.target == target)
        {
            self.clear();
        }
    }

    pub(super) fn clear(&mut self) {
        self.request = None;
        self.panel = None;
    }
}

impl BrowserShell {
    pub(super) fn update_tab_hover(
        &mut self,
        window: Retained<NSWindow>,
        position: Point<Pixels>,
        mouse_pressed: bool,
    ) {
        let Some(request) = self.tab_hover.request.as_ref() else {
            return;
        };
        if mouse_pressed
            || self.focus_mode
            || self.peek.is_some()
            || self.address_editing.get()
            || self.tab_group_menu.is_some()
            || request.space != self.space_id
            || request.top_tabs != self.top_tabs
            || (!self.top_tabs && !self.sidebar_open)
            || !request.area.get().contains(&position)
        {
            self.tab_hover.clear();
            return;
        }
        if self.tab_hover.panel.is_none()
            && request.entered_at.elapsed() >= Duration::from_millis(500)
        {
            self.tab_hover.panel = self
                .hover_preview_lines(&request.target)
                .and_then(|lines| TabHoverPanel::show(window, &lines));
        }
    }
}
