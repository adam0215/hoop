//! Pure view state. The desktop host resolves requests off the event loop.
use super::*;
use alloc::vec::Vec;
use hoop_core::library::Provider;
use hoop_design::board::{Choice, ThreadView};

const INITIAL_THREADS: usize = 5;
pub const RECENT_LIMIT: usize = 10;

pub enum Request {
    Recent(u64),
    Watch(Option<String>),
    Lookup(String),
    Ask(ProjectId, String),
}

pub struct Thread {
    pub id: String,
    pub name: String,
    pub updated: i64,
    pub unavailable: Option<&'static str>,
}

pub enum SendError {
    Failed(String),
    Unconfirmed,
}

enum Delivery {
    Notice(i64, String),
    Unconfirmed,
}

pub enum Response {
    Recent(u64, Result<Vec<Thread>, String>),
    Read(String, Result<Thread, String>),
    Sent(ProjectId, String, Result<(), SendError>),
}

#[derive(Default)]
struct Cached {
    name: String,
    refreshed: Option<i64>,
    available: bool,
    state: String,
}

#[derive(Default)]
pub(super) struct Connections {
    cache: BTreeMap<String, Cached>,
    generation: u64,
    pub(super) menu: Option<Vec<Choice>>,
    expanded: bool,
    notice: String,
    pending: BTreeMap<ProjectId, String>,
    delivery: BTreeMap<ProjectId, Delivery>,
}

impl Connections {
    fn visible(&self) -> Option<&[Choice]> {
        let choices = self.menu.as_deref()?;
        let limit = if self.expanded {
            RECENT_LIMIT
        } else {
            INITIAL_THREADS
        };
        Some(&choices[..choices.len().min(limit)])
    }

    fn has_more(&self) -> bool {
        !self.expanded
            && self
                .menu
                .as_ref()
                .is_some_and(|choices| choices.len() > INITIAL_THREADS)
    }
}

impl Desktop {
    pub(super) fn thread_title<'a>(&'a self, entry: &Entry) -> &'a str {
        self.connections
            .cache
            .get(&entry.details.external_thread)
            .map(|t| t.name.as_str())
            .filter(|name| !name.is_empty())
            .unwrap_or("Codex")
    }

    pub(super) fn thread_view<'a>(&'a self, e: &Entry) -> Option<ThreadView<'a>> {
        if !self.host.integrated() || e.details.provider == Provider::Claude {
            return None;
        }
        let c = &self.connections;
        let id = e.project.id();
        let linked = e.details.provider == Provider::Codex;
        let cache = c.cache.get(&e.details.external_thread);
        let pending = c.pending.contains_key(&id);
        let delivery = c.delivery.get(&id);
        let unconfirmed = matches!(delivery, Some(Delivery::Unconfirmed));
        let notice = match delivery {
            Some(Delivery::Notice(at, message)) if self.host.now() - at < 6 => {
                Some(message.as_str())
            }
            _ => None,
        };
        let status = if unconfirmed {
            "Delivery unknown. Check the thread in Codex before retrying."
        } else if pending {
            "Sending…"
        } else if c.menu.is_some() && !c.notice.is_empty() {
            &c.notice
        } else if let Some(message) = notice {
            message
        } else if !linked {
            ""
        } else {
            cache.map_or("Connecting…", |t| t.state.as_str())
        };
        Some(ThreadView {
            project: id,
            generation: c.generation,
            linked,
            title: if linked {
                self.thread_title(e)
            } else {
                "Link a Codex thread"
            },
            status,
            unconfirmed,
            action: (linked
                && cache.is_some_and(|t| t.available)
                && !pending
                && !unconfirmed
                && notice.is_none())
            .then_some("Ask Codex to review"),
            menu: c.visible(),
            more: c.has_more(),
        })
    }

    pub(super) fn close_threads(&mut self) {
        self.connections.menu = None;
        self.connections.notice.clear();
    }

    pub(super) fn watch_thread(&mut self) {
        self.close_threads();
        self.connections.generation += 1;
        if !self.host.integrated() {
            return;
        }
        let thread = match self.route {
            Route::Canvas(id) => self
                .library
                .entry(id)
                .filter(|e| e.details.provider == Provider::Codex)
                .map(|e| e.details.external_thread.clone()),
            Route::Welcome | Route::Home | Route::Settings | Route::New => None,
        };
        if let Some(key) = &thread {
            let item = self.connections.cache.entry(key.clone()).or_default();
            item.available = false;
            item.state = "Connecting…".into();
        }
        if !self.host.thread_request(Request::Watch(thread.clone()))
            && let Some(key) = thread
        {
            self.connections.cache.entry(key).or_default().state = "Offline".into();
        }
    }

    pub(super) fn lookup(&mut self, id: ProjectId) {
        if !self.host.integrated() {
            return;
        }
        let Some(e) = self
            .library
            .entry(id)
            .filter(|e| e.details.provider == Provider::Codex)
        else {
            return;
        };
        let key = &e.details.external_thread;
        let item = self.connections.cache.entry(key.clone()).or_default();
        let now = self.host.now();
        if item.refreshed.is_none_or(|t| now - t >= 30)
            && self.host.thread_request(Request::Lookup(key.clone()))
        {
            item.refreshed = Some(now);
        }
    }

    pub(super) fn thread_action(&mut self, action: Action) {
        let Route::Canvas(id) = self.route else {
            return;
        };
        let Some(e) = self.library.entry(id) else {
            return;
        };
        if !self.host.integrated() {
            return;
        }
        match action {
            Action::Threads => {
                let c = &mut self.connections;
                c.generation += 1;
                c.menu = Some(Vec::new());
                c.expanded = false;
                c.notice = if self.host.thread_request(Request::Recent(c.generation)) {
                    "Loading threads…"
                } else {
                    "Connection unavailable"
                }
                .into();
            }
            Action::MoreThreads => {
                if self.connections.has_more() {
                    self.connections.expanded = true;
                }
            }
            Action::Unlink | Action::Choose(_) => {
                let Some(menu) = self.connections.visible() else {
                    return;
                };
                if self.connections.pending.contains_key(&id) {
                    return;
                }
                let (provider, key) = if let Action::Choose(index) = action {
                    let Some(choice) = menu.get(index) else {
                        return;
                    };
                    (Provider::Codex, choice.id.as_str())
                } else {
                    (Provider::Local, "")
                };
                if e.details.provider == provider && e.details.external_thread == key {
                    self.close_threads();
                    return;
                }
                if let Some(change) = self.library.link(id, provider, key) {
                    self.host.save(change);
                    self.connections.delivery.remove(&id);
                    self.watch_thread();
                }
            }
            Action::DismissDelivery(project, generation) => {
                if project == id
                    && generation == self.connections.generation
                    && self.connections.menu.is_some()
                    && matches!(
                        self.connections.delivery.get(&id),
                        Some(Delivery::Unconfirmed)
                    )
                {
                    self.connections.delivery.remove(&id);
                    self.close_threads();
                }
            }
            Action::Ask(project, generation)
                if id == project && generation == self.connections.generation =>
            {
                if !self.thread_view(e).is_some_and(|v| v.action.is_some()) {
                    return;
                }
                let key = e.details.external_thread.clone();
                if self.host.thread_request(Request::Ask(id, key.clone())) {
                    self.connections.pending.insert(id, key);
                } else {
                    self.connections
                        .delivery
                        .insert(id, Delivery::Notice(self.host.now(), "Queue full".into()));
                }
            }
            Action::Register
            | Action::Open(_)
            | Action::Back
            | Action::Settings
            | Action::Appearance(_)
            | Action::ToggleSort
            | Action::Sort(_)
            | Action::ClearSearch
            | Action::New
            | Action::Create
            | Action::Comments
            | Action::CloseMenu
            | Action::Lookup(_)
            | Action::Ask(..) => {}
        }
    }

    pub fn thread_response(&mut self, response: Response) {
        let c = &mut self.connections;
        match response {
            Response::Recent(n, result) => {
                if c.menu.is_none() || c.generation != n {
                    return;
                }
                match result {
                    Ok(threads) => {
                        c.notice = if threads.is_empty() {
                            "No recent threads".into()
                        } else {
                            String::new()
                        };
                        c.menu = Some(
                            threads
                                .into_iter()
                                .take(RECENT_LIMIT)
                                .map(|t| {
                                    c.cache.entry(t.id.clone()).or_default().name = t.name.clone();
                                    let short =
                                        t.id.chars()
                                            .rev()
                                            .take(8)
                                            .collect::<Vec<_>>()
                                            .into_iter()
                                            .rev()
                                            .collect::<String>();
                                    Choice {
                                        name: t.name,
                                        id: t.id,
                                        detail: format!(
                                            "{}  ·  {}  ·  …{}",
                                            self.host.date(t.updated),
                                            self.host.time(t.updated),
                                            short
                                        ),
                                    }
                                })
                                .collect(),
                        );
                    }
                    Err(error) => c.notice = error,
                }
            }
            Response::Read(key, result) => {
                let item = c.cache.entry(key.clone()).or_default();
                item.refreshed = Some(self.host.now());
                item.available = false;
                match result {
                    Ok(t) if t.id == key => {
                        item.name = t.name;
                        item.available = t.unavailable.is_none();
                        item.state = t.unavailable.unwrap_or("Connected").into();
                    }
                    _ => item.state = "Offline".into(),
                }
            }
            Response::Sent(id, key, result) => {
                if c.pending.get(&id) != Some(&key) {
                    return;
                }
                c.pending.remove(&id);
                let delivery = match result {
                    Ok(()) => Delivery::Notice(self.host.now(), "Request sent".into()),
                    Err(SendError::Failed(error)) => Delivery::Notice(self.host.now(), error),
                    Err(SendError::Unconfirmed) => Delivery::Unconfirmed,
                };
                c.delivery.insert(id, delivery);
            }
        }
    }
}
