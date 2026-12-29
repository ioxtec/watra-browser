use super::BrowserShell;
use crate::site_data::{Outcome, Overview, Request, ScheduledClear, Sites, Task, origin};
use std::{
    collections::HashMap,
    rc::Rc,
    time::{Duration, Instant},
};

#[derive(Default)]
pub(super) struct SiteData {
    scheduled: HashMap<String, ScheduledClear>,
    task: Option<(Instant, Task)>,
    space: String,
    sites: Rc<Sites>,
    message: Option<&'static str>,
}

impl BrowserShell {
    pub(crate) fn site_overview(&self) -> Overview {
        let data = &self.site_data;
        let current = data.space == self.space_id;
        Overview {
            busy: data.task.is_some(),
            scheduled: data.scheduled.contains_key(&self.space_id),
            persistent: self.session_store.is_some() && !self.is_private(),
            sites: if current {
                data.sites.clone()
            } else {
                Rc::default()
            },
            message: if current { data.message } else { None },
        }
    }

    pub(super) fn release_site_data(&mut self, space: &str) {
        if self.site_data.space == space {
            self.site_data.task = None;
            self.site_data.message = None;
            self.invalidate_site_list(space);
        }
    }

    pub(super) fn invalidate_site_list(&mut self, space: &str) {
        if self.site_data.space == space {
            self.site_data.sites = Rc::default();
            self.site_data.space.clear();
        }
    }

    pub(crate) fn scan_sites(&mut self, space: &str) {
        if space != self.space_id {
            return;
        }
        let mut sites = Sites::new();
        for visit in self.history_visits(space, None, 200).unwrap_or_default() {
            if let Some(site) = origin(&visit.url) {
                sites.entry(site).or_default();
            }
        }
        if let Some(site) = self.current_page_url().as_deref().and_then(origin) {
            sites.entry(site).or_default();
        }
        self.start_site_task(space, Request::Scan(sites));
    }

    pub(crate) fn start_site_task(&mut self, space: &str, request: Request) {
        if space != self.space_id || self.site_data.task.is_some() {
            return;
        }
        let data = &mut self.site_data;
        data.space = space.to_owned();
        data.sites = Rc::default();
        data.task = self
            .renderer
            .site_task(space, request)
            .map(|task| (Instant::now(), task));
        data.message = data.task.is_none().then_some("sites-failed");
    }

    pub(crate) fn poll_site_data(&mut self) -> bool {
        let data = &mut self.site_data;
        let Some((started, task)) = &mut data.task else {
            return false;
        };
        let result = match task() {
            Some(result) => result,
            None if started.elapsed() > Duration::from_secs(30) => Outcome::Failed,
            None => return false,
        };
        data.task = None;
        data.message = match result {
            Outcome::Sites(sites, complete) => {
                let empty = sites.is_empty();
                data.sites = Rc::new(sites);
                if complete {
                    empty.then_some("sites-empty")
                } else {
                    Some("sites-limited")
                }
            }
            Outcome::Cleared => {
                crate::diagnostics::event("site.data.cleared");
                Some("sites-cleared")
            }
            Outcome::Failed => Some("sites-failed"),
        };
        true
    }

    pub(crate) fn schedule_space_clear(&mut self, space: &str, enable: bool) {
        if self.space_id != space {
            return;
        }
        let data = &mut self.site_data;
        if data.space != space {
            data.sites = Rc::default();
        }
        data.space = space.to_owned();
        data.message = None;
        if !enable {
            data.scheduled.remove(space);
        } else if let Some(clear) = self.renderer.prepare_space_clear(space) {
            data.scheduled.insert(space.to_owned(), clear);
        } else {
            data.message = Some("sites-failed");
        }
    }

    pub(crate) fn take_space_clears(&mut self) -> Vec<ScheduledClear> {
        self.site_data.task = None;
        self.site_data
            .scheduled
            .drain()
            .map(|(_, clear)| clear)
            .collect()
    }
}
