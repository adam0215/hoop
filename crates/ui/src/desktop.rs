use crate::Previews;
use core::cell::{Cell, OnceCell};
use hoop_core::{FrameId, library::Entry};
use hoop_design::Waker;
mod feedback;
mod gestures;
pub use gestures::Arrow;
mod previews;
pub use previews::PreviewRequest;
mod sidebar;
pub mod threads;
/// Return true only if this update changes the visible tree.
pub type Update = Box<dyn FnOnce(&mut Desktop) -> bool>;
use alloc::{boxed::Box, collections::BTreeMap, format, string::String};
use hoop_core::library::{Change, Destination, Details, LOCAL_USER, Library, Sort};
use hoop_core::{Camera, ProjectId, ThreadId};
use hoop_design::{
    Cx, Theme, Tile,
    board::{Board, Gesture, Motion, Navigation, PAD, Panel},
    chrome::{Action, Chrome, Controls, Home, Page, ProjectList, ProjectRow, TextEdit},
};

pub trait Host {
    fn integrated(&self) -> bool {
        false
    }
    fn thread_request(&self, _request: threads::Request) -> bool {
        false
    }
    fn now(&self) -> i64;
    fn date(&self, unix: i64) -> String;
    fn time(&self, unix: i64) -> String;
    fn start(&mut self, wake: Waker);
    fn poll(&mut self) -> Option<Update>;
    fn request(&self, entry: &Entry, request: PreviewRequest);
    fn save(&mut self, change: Change);
    fn save_failed(&self) -> bool {
        false
    }
    fn local_details(&self, name: String) -> Details;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    Welcome,
    Home,
    Settings,
    New,
    Canvas(ProjectId),
}

#[derive(Default)]
enum Restore {
    #[default]
    Ready,
    Pending {
        last: ProjectId,
        open: Option<ProjectId>,
    },
    Failed,
}

pub struct Desktop {
    restore: Restore,
    pub library: Library,
    host: Box<dyn Host>,
    save_failed: bool,
    connections: threads::Connections,
    route: Route,
    return_to: Route,
    search: TextEdit,
    name: TextEdit,
    sort: Sort,
    menu: bool,
    base: Camera,
    motion: Motion,
    sidebar: sidebar::Sidebar,
    gestures: gestures::Gestures,
    feedback: feedback::Feedback,
    size: Cell<(f32, f32)>,
    versions: BTreeMap<FrameId, (PreviewRequest, bool)>,
    previews: Previews,
    themes: [OnceCell<Theme>; 2],
}

impl Desktop {
    pub fn new(library: Library, host: Box<dyn Host>) -> Self {
        let route = if library.users.contains_key(&LOCAL_USER) {
            Route::Home
        } else {
            Route::Welcome
        };
        Self {
            library,
            host,
            save_failed: false,
            connections: Default::default(),
            route,
            return_to: Route::Home,
            search: TextEdit::new(""),
            name: TextEdit::new(""),
            sort: Sort::Newest,
            menu: false,
            base: Camera::default(),
            motion: Motion::default(),
            sidebar: Default::default(),
            gestures: Default::default(),
            feedback: Default::default(),
            size: Cell::new((1080., 800.)),
            versions: Default::default(),
            previews: Previews::default(),
            themes: Default::default(),
            restore: Restore::Ready,
        }
    }

    pub fn begin_restore(&mut self) {
        if let Some(entry) = self.library.projects.last() {
            self.restore = Restore::Pending {
                last: entry.project.id(),
                open: None,
            };
        }
    }

    pub fn finish_restore(&mut self) -> bool {
        if let Restore::Pending { open: Some(id), .. } = core::mem::take(&mut self.restore) {
            self.act(Action::Open(id));
            return true;
        }
        false
    }

    pub fn restore_failed(&mut self) {
        self.restore = Restore::Failed;
    }

    pub fn connected(&mut self) -> bool {
        if matches!(self.route, Route::Canvas(_)) {
            self.watch_thread();
            return true;
        }
        false
    }

    pub fn start(&mut self, wake: Waker) {
        self.host.start(wake);
    }

    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        if !self.save_failed && self.host.save_failed() {
            self.save_failed = true;
            changed = true;
        }
        while let Some(update) = self.host.poll() {
            changed |= update(self);
        }
        changed
    }

    pub fn agent_update<T>(&mut self, apply: impl FnOnce(&mut Library, &mut dyn Host) -> T) -> T {
        let previous = match self.route {
            Route::Canvas(id) => self.library.entry(id).map(|e| e.camera),
            Route::Home | Route::New | Route::Settings | Route::Welcome => None,
        };
        let result = apply(&mut self.library, self.host.as_mut());
        self.gestures.reconcile(&self.library);
        if self.route == Route::Welcome && self.library.users.contains_key(&LOCAL_USER) {
            self.route = Route::Home;
            self.name = TextEdit::new("");
        }
        if let Route::Canvas(id) = self.route
            && let Some(e) = self.library.entry(id)
            && previous != Some(e.camera)
        {
            self.gestures.interrupt();
            self.motion.reset();
            self.base = e.camera;
        }
        result
    }

    pub fn show_destination(&mut self, destination: Destination) -> Result<(), &'static str> {
        let project = match destination {
            Destination::Project(id) => id,
            Destination::Frame(frame) => frame.project,
        };
        let entry = self.library.entry(project).ok_or("Unknown project")?;
        if let Destination::Frame(frame) = destination
            && entry.project.frame(frame).is_none()
        {
            return Err("Unknown frame");
        }
        if self.route != Route::Canvas(project) {
            let creating = self.route == Route::New
                || (self.route == Route::Settings && self.return_to == Route::New);
            if self.composing() || (creating && !self.name.text.is_empty()) {
                return Err("Finish the current draft in Hoop before switching projects");
            }
            self.act(Action::Open(project));
            if self.route != Route::Canvas(project) {
                return Err("Hoop could not open this project");
            }
        }
        if let Destination::Frame(frame) = destination {
            self.focus_frame(frame, self.available(self.size.get()));
        }
        Ok(())
    }

    pub fn route(&self) -> Route {
        self.route
    }

    pub fn view(&self, cx: &mut Cx<Self>) -> Page {
        let size = cx.window_size();
        self.size.set(size);
        let dark = self.library.appearance.dark(cx.system_dark());
        let chrome = Chrome::new(dark);
        if matches!(self.restore, Restore::Failed) {
            return chrome.restore_error();
        }
        chrome.tooltips(cx);
        let page = self.page(chrome, size, dark);
        if self.save_failed {
            chrome.save_warning(page, size)
        } else {
            page
        }
    }

    fn page(&self, chrome: Chrome, size: (f32, f32), dark: bool) -> Page {
        match self.route {
            Route::Welcome => chrome.welcome::<Self>(size, &self.name),
            Route::Settings => chrome.settings::<Self>(size, self.library.appearance),
            Route::New => chrome.new_project::<Self>(size, &self.name),
            Route::Canvas(id) => {
                if let Some(entry) = self.library.entry(id) {
                    let theme = self.themes[usize::from(dark)].get_or_init(|| Theme::new(dark));
                    let mut surface = theme.surface();
                    let padded = self.base.pan(PAD.into(), PAD.into());
                    if let Ok(viewport) =
                        padded.viewport((size.0 + 2. * PAD).into(), (size.1 + 2. * PAD).into())
                    {
                        let visible: alloc::vec::Vec<_> =
                            self.gestures.visible(entry, viewport).collect();
                        let count = visible.len();
                        let candidates = previews::candidates(
                            &visible,
                            entry.project.selected(),
                            self.available(size),
                        );
                        for (frame, rect) in visible {
                            let tile = Tile {
                                key: format!("frame-{}-{}", id.0, frame.number),
                                label: entry.project.frame_name(frame).unwrap_or_default().into(),
                                rect,
                                selected: entry.project.selected() == Some(frame),
                                preview: if candidates
                                    .as_ref()
                                    .is_none_or(|ids| ids.contains(&frame))
                                {
                                    self.preview(entry, frame, count)
                                } else {
                                    None
                                },
                            };
                            surface = surface.variant::<Self>(
                                tile,
                                frame,
                                chrome,
                                entry.meta(frame).is_some_and(|m| m.favorite),
                                self.gestures.space,
                                size,
                            );
                        }
                    }
                    let available = self.available(size);
                    surface = self.pins(surface, chrome, entry, available);
                    surface = self.decorate(surface, entry, chrome, padded, available);
                    let page = chrome.board::<Self>(
                        Board {
                            name: &entry.details.name,
                            size,
                            thread: self.thread_view(entry),
                            motion: &self.motion,
                            panel: self.panel(),
                            space: self.gestures.space,
                        },
                        surface,
                        self.reviews(entry),
                    );
                    return self.composer(page, chrome, entry, available);
                }
                self.home(chrome, size)
            }
            Route::Home => self.home(chrome, size),
        }
    }

    fn available(&self, size: (f32, f32)) -> (f32, f32) {
        let inset = hoop_design::board::panel_inset(size.0, self.panel());
        ((size.0 - inset).max(1.), size.1)
    }

    pub fn shortcut(&mut self, key: &str, down: bool) -> bool {
        if !matches!(self.route, Route::Canvas(_)) || self.composing() {
            return false;
        }
        match key {
            " " => self.space(down),
            "b" | "B" if down => self.act(Action::Comments),
            "c" | "C" if down => self.feedback.hidden = !self.feedback.hidden,
            _ => return false,
        }
        true
    }

    fn home(&self, chrome: Chrome, size: (f32, f32)) -> Page {
        let rows = self.library.search_indices(&self.search.text, self.sort);
        chrome.home::<Self>(
            size,
            Home {
                search: &self.search,
                sort: self.sort,
                menu: self.menu,
                empty: self.library.projects.is_empty(),
            },
            rows,
        )
    }
}

impl ProjectList for Desktop {
    fn project_row(&self, index: usize) -> ProjectRow<'_> {
        let e = &self.library.projects[index];
        ProjectRow {
            id: e.project.id(),
            name: &e.details.name,
            date: &e.details.date,
            provider: e.details.provider,
            thread: self.thread_title(e),
        }
    }
}

impl Controls for Desktop {
    fn search(&mut self) -> &mut TextEdit {
        if let Restore::Pending { open, .. } = &mut self.restore {
            *open = None;
        }
        &mut self.search
    }
    fn name(&mut self) -> &mut TextEdit {
        &mut self.name
    }
    fn act(&mut self, action: Action) {
        if let Restore::Pending { last, open } = &mut self.restore {
            if let Action::Open(id) = action
                && id <= *last
            {
                *open = Some(id);
                return;
            }
            if !matches!(action, Action::Lookup(_)) {
                *open = None;
            }
        }
        if self.route == Route::Welcome {
            if matches!(action, Action::Register)
                && let Some(change) = self.library.register(&self.name.text)
            {
                self.host.save(change);
                self.name = TextEdit::new("");
                self.route = Route::Home;
            }
            return;
        }
        if matches!(action, Action::Open(_) | Action::Back | Action::Settings) {
            let settings_round_trip = matches!(action, Action::Settings)
                || (self.route == Route::Settings && matches!(action, Action::Back));
            if !settings_round_trip || !self.composing() {
                self.cancel_draft();
            }
            self.gestures = Default::default();
        }
        let menu = self.menu;
        self.menu = false;
        match action {
            Action::Open(id) => {
                if let Some(e) = self.library.entry(id) {
                    self.route = Route::Canvas(id);
                    self.base = e.camera;
                    self.motion.reset();
                }
            }
            Action::Back => {
                self.route = if self.route == Route::Settings {
                    if let Route::Canvas(id) = self.return_to
                        && let Some(entry) = self.library.entry(id)
                    {
                        self.base = entry.camera;
                        self.motion.reset();
                    }
                    self.return_to
                } else {
                    Route::Home
                };
            }
            Action::Settings => {
                if self.route != Route::Settings {
                    self.return_to = self.route;
                    self.route = Route::Settings;
                }
            }
            Action::Appearance(a) => {
                self.library.appearance = a;
                self.host.save(Change::Appearance(a));
            }
            Action::Sort(sort) => self.sort = sort,
            Action::ToggleSort => self.menu = !menu,
            Action::Register | Action::CloseMenu => self.close_threads(),
            Action::Threads
            | Action::MoreThreads
            | Action::Choose(_)
            | Action::Unlink
            | Action::DismissDelivery(..)
            | Action::Ask(..) => self.thread_action(action),
            Action::Lookup(id) => self.lookup(id),
            Action::ClearSearch => self.search = TextEdit::new(""),
            Action::New => {
                self.name = TextEdit::new("");
                self.route = Route::New;
            }
            Action::Create => {
                let name = self.name.text.trim();
                if name.is_empty() {
                    return;
                }
                let details = self.host.local_details(name.into());
                // Zero denotes a project with no external harness attached.
                let event = self.library.add(details, ThreadId(0));
                if let Change::Create(id, _, _) = event {
                    self.host.save(event);
                    self.search = TextEdit::new("");
                    self.act(Action::Open(id));
                }
            }
            Action::Comments => self.toggle_panel(Panel::Comments),
        }
        if matches!(action, Action::Open(_) | Action::Back | Action::Settings) {
            self.watch_thread();
        }
    }
}

impl Navigation for Desktop {
    fn navigate(&mut self, gesture: Gesture, size: (f32, f32)) -> bool {
        let Route::Canvas(id) = self.route else {
            return false;
        };
        let Some(e) = self.library.entry(id) else {
            return false;
        };
        // A late pointer event must not override a remote camera change,
        // cancel a new focus flight, or pan a different project.
        let (next, cancelled_placement) = match gesture {
            Gesture::Start => {
                let cancelled = self.gestures.interrupt();
                self.gestures.pan_start = Some(e.camera);
                return !cancelled;
            }
            Gesture::Drag(x, y) => {
                let Some(start) = self.gestures.pan_start else {
                    return false;
                };
                (start.pan(x, y), false)
            }
            Gesture::Pan(x, y) => (e.camera.pan(x, y), self.gestures.interrupt()),
            Gesture::Zoom(p, factor) => (e.camera.zoom_at(p, factor), self.gestures.interrupt()),
        };
        if e.camera != next
            && let Some(change) = self.library.move_camera(id, next)
        {
            self.host.save(change);
        }
        if !cancelled_placement && !self.composing() && self.motion.update(self.base, next, size) {
            return true;
        }
        self.motion.reset();
        self.base = next;
        false
    }
}
