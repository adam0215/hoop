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
mod tabs;
pub mod threads;
/// Return true only if this update changes the visible tree.
pub type Update = Box<dyn FnOnce(&mut Desktop) -> bool>;
use alloc::{boxed::Box, collections::BTreeMap, format, string::String};
use hoop_core::library::{Change, Destination, Details, LOCAL_USER, Library, Sort};
use hoop_core::{Camera, ProjectId, ThreadId, tabs::Command as TabCommand};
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

pub struct Desktop {
    restore_failed: bool,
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
    overflow: bool,
    hovered_tab: Option<u64>,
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
        let (route, base) = if !library.users.contains_key(&LOCAL_USER) {
            (Route::Welcome, Camera::default())
        } else if let Some(entry) = library
            .tabs
            .active()
            .project
            .and_then(|id| library.entry(id))
        {
            (Route::Canvas(entry.project.id()), entry.camera)
        } else {
            (Route::Home, Camera::default())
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
            overflow: false,
            hovered_tab: None,
            base,
            motion: Motion::default(),
            sidebar: Default::default(),
            gestures: Default::default(),
            feedback: Default::default(),
            size: Cell::new((1080., 800.)),
            versions: Default::default(),
            previews: Previews::default(),
            themes: Default::default(),
            restore_failed: false,
        }
    }

    pub fn restore_failed(&mut self) {
        self.restore_failed = true;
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
        if matches!(self.route, Route::Canvas(_)) {
            self.watch_thread();
        }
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
        let before = self.library.tabs.active();
        let count = self.library.tabs.slots().len();
        self.library.tabs.draft = self.has_draft();
        let result = apply(&mut self.library, self.host.as_mut());
        self.library.tabs.draft = false;
        self.save_tabs();
        if before != self.library.tabs.active() || count != self.library.tabs.slots().len() {
            self.sync_tabs(before);
        }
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
            if self.has_draft() {
                return Err("Finish the current draft in Hoop before switching projects");
            }
            if let Some(tab) = self
                .library
                .tabs
                .slots()
                .iter()
                .find(|t| t.project == Some(project))
                .copied()
            {
                self.apply_tab(TabCommand::Select(tab.id))?;
                self.activate_tab();
                self.trim_tabs();
            } else {
                self.act(Action::Open(project));
            }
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
        if self.restore_failed {
            return chrome.restore_error();
        }
        chrome.tooltips(cx);
        let page = self.page(chrome, size, dark);
        let page = self.with_tabs(cx, chrome, size, page);
        if self.save_failed {
            chrome.save_warning(page, size)
        } else {
            page
        }
    }

    fn with_tabs(&self, cx: &Cx<Self>, chrome: Chrome, size: (f32, f32), page: Page) -> Page {
        if self.route == Route::Welcome {
            return page;
        }
        let tabs = &self.library.tabs;
        let mut insets = cx.chrome_insets();
        // Headless Rune reports simulated traffic lights separately from
        // native caption insets. Respect right-hand controls in RTL windows.
        if insets.leading == 0. && insets.trailing == 0. {
            insets.leading = cx.titlebar_inset();
        }
        let layout = hoop_design::tabs::Layout::new(size.0, tabs.slots().len(), insets);
        tabs.capacity(layout.capacity());
        chrome.tabs::<Self>(
            page,
            size,
            layout,
            self.overflow,
            (0..tabs.slots().len()).map(|i| {
                let t = tabs.displayed(i);
                hoop_design::tabs::Item {
                    id: t.id,
                    active: t.id == tabs.active().id,
                    hovered: self.hovered_tab == Some(t.id),
                    name: t
                        .project
                        .and_then(|id| self.library.entry(id))
                        .map_or("Projects", |e| e.details.name.as_str()),
                }
            }),
        )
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
        &mut self.search
    }
    fn name(&mut self) -> &mut TextEdit {
        &mut self.name
    }
    fn act(&mut self, action: Action) {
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
        if matches!(action, Action::Back | Action::Settings) {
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
                if self.library.entry(id).is_some() {
                    self.replace_active(Some(id));
                }
                return;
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
                    self.replace_active(None);
                    return;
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
        if matches!(action, Action::Back | Action::Settings) {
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
