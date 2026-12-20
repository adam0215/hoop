use crate::Previews;
use core::cell::{Cell, OnceCell, RefCell};
use hoop_core::{FrameId, TabId, library::Entry};
use hoop_design::Waker;
mod feedback;
mod live;
pub use live::WebRequest;
mod gestures;
pub use gestures::Arrow;
mod previews;
pub use previews::{PreviewRequest, visible_previews};
pub const INITIAL_SIZE: (f32, f32) = (1080., 800.);
mod sidebar;
mod tabs;
pub mod threads;
/// Return true only if this update changes the visible tree.
pub type Update = Box<dyn FnOnce(&mut Desktop) -> bool>;
use alloc::{boxed::Box, collections::BTreeMap, format, string::String};
use hoop_core::library::{Change, Destination, Details, LOCAL_USER, Library, Sort};
use hoop_core::{
    Camera, ProjectId,
    tabs::{Command as TabCommand, HOME_ID},
};
use hoop_design::{
    Cx, Theme, Tile,
    board::{Board, Gesture, Motion, Navigation, PAD, Panel},
    chrome::{Action, Chrome, Controls, Home, Page, ProjectList, ProjectRow, TextEdit},
};

pub trait Host {
    fn web(&self, _: WebRequest) -> bool {
        false
    }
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
    /// Replace the previous foreground demand, highest priority first.
    fn request_visible(&self, entry: &Entry, requests: &[PreviewRequest]) {
        for &request in requests {
            self.request(entry, request);
        }
    }
    fn clear_visible(&self) {}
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
    tips: hoop_design::tooltip::Tips,
    route: Route,
    return_to: Route,
    search: TextEdit,
    name: TextEdit,
    name_rejections: u64,
    sort: Sort,
    menu: bool,
    overflow: bool,
    hovered_tab: Option<TabId>,
    base: Camera,
    motion: Motion,
    sidebar: sidebar::Sidebar,
    playback: live::Playback,
    arriving: Option<(FrameId, i64)>,
    gestures: gestures::Gestures,
    feedback: feedback::Feedback,
    size: Cell<(f32, f32)>,
    versions: BTreeMap<FrameId, (PreviewRequest, previews::Status)>,
    previews: Previews,
    demand: RefCell<previews::Demand>,
    themes: [OnceCell<Theme>; 2],
}

impl Desktop {
    pub fn new(library: Library, host: Box<dyn Host>) -> Self {
        let (route, base) = if !library.users.contains_key(&LOCAL_USER) {
            (Route::Welcome, Camera::default())
        } else {
            Self::active_view(&library)
        };
        Self {
            arriving: None,
            library,
            host,
            save_failed: false,
            connections: Default::default(),
            tips: Default::default(),
            route,
            return_to: Route::Home,
            search: TextEdit::new(""),
            name: TextEdit::new(""),
            name_rejections: 0,
            sort: Sort::Newest,
            menu: false,
            overflow: false,
            hovered_tab: None,
            base,
            motion: Motion::default(),
            sidebar: Default::default(),
            playback: Default::default(),
            gestures: Default::default(),
            feedback: Default::default(),
            size: Cell::new(INITIAL_SIZE),
            versions: Default::default(),
            previews: Previews::default(),
            demand: RefCell::default(),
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
        if self.restore_failed {
            return;
        }
        self.host.start(wake);
        if self.host.integrated() {
            self.connected();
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

    fn move_camera(&mut self, id: ProjectId, camera: Camera) {
        // The writer coalesces consecutive updates up to the next tab change.
        // This also preserves the last frame of an interrupted focus animation.
        if camera != self.library.tabs.active().camera
            && let Some(change) = self.library.move_camera(id, camera)
        {
            self.host.save(change);
        }
    }

    fn reset_motion(&mut self) {
        self.motion.reset();
        self.base = self.library.tabs.active().camera;
        // The retained rectangles are relative to the old base until view runs.
        self.demand.get_mut().visible.clear();
    }

    /// Local and remote commands share draft protection and window cleanup.
    fn update_library<T>(&mut self, apply: impl FnOnce(&mut Library, &mut dyn Host) -> T) -> T {
        let hidden = self.hidden();
        self.library.tabs.draft = self.has_draft();
        let result = apply(&mut self.library, self.host.as_mut());
        self.library.tabs.draft = false;
        self.sync_tabs();
        if self.hidden() != hidden {
            self.interrupt_gesture();
            self.clear_history_hover();
            self.tips.clear();
            self.close_threads();
            self.overflow = false;
        }
        result
    }

    pub fn agent_update<T>(&mut self, apply: impl FnOnce(&mut Library, &mut dyn Host) -> T) -> T {
        let previous = self.library.tabs.active().camera;
        let first = self.library.tabs.active().project.and_then(|project| {
            Some(FrameId {
                project,
                number: self.library.entry(project)?.project.next_number(),
            })
        });
        let result = self.update_library(apply);
        // MCP validation can finish well after the revision timestamp.
        // Animate on publication, never when reopening an existing project.
        if let Some(first) = first
            && self.route == Route::Canvas(first.project)
            && self
                .library
                .entry(first.project)
                .is_some_and(|e| e.project.next_number() > first.number)
        {
            self.arriving = Some((first, self.host.now()));
        }
        self.gestures.reconcile(&self.library);
        if self.route == Route::Welcome && self.library.users.contains_key(&LOCAL_USER) {
            self.route = Route::Home;
            self.name = TextEdit::new("");
        }
        if matches!(self.route, Route::Canvas(_)) && previous != self.library.tabs.active().camera {
            self.interrupt_gesture();
            self.reset_motion();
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
            let tabs = &self.library.tabs;
            let command = tabs
                .slots()
                .iter()
                .find(|tab| tab.project == Some(project))
                .map_or_else(
                    || TabCommand::open(project, tabs.active_slot()),
                    |tab| TabCommand::Select(tab.id),
                );
            self.request_tab(command)?;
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

    fn tip_title(&self, subject: hoop_design::tooltip::Subject) -> Option<String> {
        use hoop_design::tooltip::{Subject, favorite_label, solve_label};
        Some(match subject {
            Subject::Thread(id) => self.thread_title(self.library.entry(id)?).into(),
            Subject::Ask(id) => {
                let view = self.thread_view(self.library.entry(id)?)?;
                format!("{} unresolved comments in {}", view.action?, view.title)
            }
            Subject::Favorite(id) => {
                favorite_label(self.library.entry(id.project)?.meta(id)?.favorite).into()
            }
            Subject::Solve(id) => {
                let Route::Canvas(project) = self.route else {
                    return None;
                };
                let comment = self
                    .library
                    .entry(project)?
                    .comments
                    .iter()
                    .find(|c| c.id == id)?;
                solve_label(comment.solved).into()
            }
        })
    }

    pub fn view(&self, cx: &mut Cx<Self>) -> Page {
        let size = cx.window_size();
        self.size.set(size);
        if self.restore_failed || !matches!(self.route, Route::Canvas(_)) {
            self.host.clear_visible();
        }
        let dark = self.library.appearance().dark(cx.system_dark());
        let chrome = Chrome::new(dark);
        if self.restore_failed {
            return chrome.restore_error();
        }
        let page = self.page(chrome, size, dark);
        let page = self.with_tabs(cx, chrome, size, page);
        let page = self
            .tips
            .overlay(page, chrome, cx, |subject| self.tip_title(subject));
        if self.save_failed {
            chrome.save_warning(page, size)
        } else {
            page
        }
    }

    fn with_tabs(&self, cx: &Cx<Self>, chrome: Chrome, size: (f32, f32), page: Page) -> Page {
        if self.route == Route::Welcome || self.hidden() {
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
        let active = tabs.active_slot();
        chrome.tabs::<Self>(
            page,
            size,
            layout,
            self.overflow,
            active.is_none(),
            (0..tabs.slots().len()).map(|i| {
                let t = tabs.displayed(i);
                hoop_design::tabs::Item {
                    id: t.id,
                    active: Some(t.id) == active,
                    hovered: self.hovered_tab == Some(t.id),
                    name: t
                        .project
                        .and_then(|id| self.library.entry(id))
                        .map_or("New Tab", |e| e.details.name.as_str()),
                }
            }),
        )
    }

    fn page(&self, chrome: Chrome, size: (f32, f32), dark: bool) -> Page {
        match self.route {
            Route::Welcome => chrome.welcome::<Self>(size, &self.name),
            Route::Settings => chrome.settings::<Self>(size, self.library.appearance()),
            Route::Canvas(id) => {
                if let Some(entry) = self.library.entry(id) {
                    let theme = self.themes[usize::from(dark)].get_or_init(|| Theme::new(dark));
                    let mut surface = theme.surface();
                    let padded = self.base.pan(PAD.into(), PAD.into());
                    let mut demand = self.demand.borrow_mut();
                    demand.visible.clear();
                    if let Ok(viewport) =
                        padded.viewport((size.0 + 2. * PAD).into(), (size.1 + 2. * PAD).into())
                    {
                        demand
                            .visible
                            .extend(self.gestures.visible(entry, viewport));
                        demand.submit(self, entry, size);
                        let now = self.host.now();
                        for &(frame, rect) in &demand.visible {
                            let playing = self.playing() == Some(frame);
                            let tile = Tile {
                                key: format!("frame-{}-{}", id.0, frame.number),
                                label: entry.project.frame_name(frame).unwrap_or_default().into(),
                                rect,
                                selected: entry.project.selected() == Some(frame),
                                preview: if playing && self.playback.image.is_some() {
                                    self.history_preview(entry, frame)
                                        .or(self.playback.image.as_ref())
                                } else {
                                    self.preview(entry, frame)
                                },
                            };
                            surface = surface.variant::<Self>(
                                tile,
                                frame,
                                chrome,
                                hoop_design::gestures::FrameControls {
                                    playing,
                                    fresh: self.arriving.is_some_and(|(first, at)| {
                                        first.project == id
                                            && frame.number >= first.number
                                            && now - at <= 1
                                    }),
                                    ..self.gestures.controls(entry, frame)
                                },
                                self.gestures.space,
                                size,
                            );
                            if playing {
                                surface = surface.browser::<Self>(frame, rect, self.playback.size);
                            }
                        }
                    } else {
                        self.host.clear_visible();
                    }
                    let available = self.available(size);
                    if entry.canvas_ui() {
                        surface = self.pins(surface, chrome, entry, available);
                        surface = self.decorate(surface, entry, chrome, padded, available);
                    }
                    let page = chrome.board::<Self>(
                        Board {
                            hidden: !entry.canvas_ui(),
                            following: entry.activity.follow,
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
                    if !entry.canvas_ui() {
                        return page;
                    }
                    let page = if self.drafting() || self.connections.menu.is_some() {
                        page
                    } else {
                        chrome.activity::<Self>(
                            page,
                            available,
                            self.playing().is_some(),
                            entry.latest().is_some(),
                        )
                    };
                    return self.composer(page, chrome, entry, available);
                }
                self.home(chrome, size)
            }
            Route::New | Route::Home => self.home(chrome, size),
        }
    }

    fn available(&self, size: (f32, f32)) -> (f32, f32) {
        let inset = if self.hidden() {
            0.
        } else {
            hoop_design::board::panel_inset(size.0, self.panel())
        };
        ((size.0 - inset).max(1.), size.1)
    }

    pub fn shortcut(&mut self, key: &str, down: bool) -> bool {
        if !matches!(self.route, Route::Canvas(_)) || self.composing() || self.overflow {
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
                name: (self.route == Route::New).then_some(&self.name),
                name_rejections: self.name_rejections,
                new_tab: self.library.tabs.active_slot().is_some(),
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
            provider: e.details.thread.as_ref().map(|t| t.provider()),
        }
    }
}

impl Controls for Desktop {
    fn tips(&mut self) -> &mut hoop_design::tooltip::Tips {
        &mut self.tips
    }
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
        let menu = self.menu;
        self.menu = false;
        match action {
            Action::Open(id) => {
                let _ = self.request_tab(TabCommand::open(id, self.library.tabs.active_slot()));
                return;
            }
            Action::Back => {
                self.route = if self.route == Route::Settings {
                    if matches!(self.return_to, Route::Canvas(_)) {
                        self.reset_motion();
                    }
                    self.return_to
                } else if self.route == Route::New {
                    self.name = TextEdit::new("");
                    Route::Home
                } else {
                    let _ = self.request_tab(TabCommand::Select(HOME_ID));
                    return;
                };
            }
            Action::Settings => {
                self.stop_playback();
                if self.route != Route::Settings {
                    self.return_to = self.route;
                    self.route = Route::Settings;
                }
            }
            Action::Appearance(a) => {
                self.host.save(self.library.set_appearance(a));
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
                if self.route == Route::New {
                    return;
                }
                self.name = TextEdit::new("");
                self.name_rejections = 0;
                self.name.focused = true;
                self.route = Route::New;
            }
            Action::Create => {
                let name = self.name.text.trim();
                if name.is_empty() {
                    return;
                }
                let details = self.host.local_details(name.into());
                let event = self.library.add(details);
                if let Change::Create(id, _) = event {
                    self.host.save(event);
                    self.search = TextEdit::new("");
                    self.name = TextEdit::new("");
                    self.act(Action::Open(id));
                }
            }
            Action::Comments => self.toggle_panel(Panel::Comments),
        }
        // Back outside Settings already went through sync_tabs. Preserve a
        // typed comment across Settings, but abandon unfinished pointer input.
        if matches!(action, Action::Back | Action::Settings) {
            if !self.composing() {
                self.cancel_draft();
            }
            self.gestures = Default::default();
            self.watch_thread();
        }
    }
}

impl Navigation for Desktop {
    fn navigate(&mut self, gesture: Gesture, size: (f32, f32)) -> bool {
        let Route::Canvas(id) = self.route else {
            return false;
        };
        // A late pointer event must not override a remote camera change,
        // cancel a new focus flight, or pan a different project.
        let dismissed_tip = self.tips.clear();
        let camera = self.library.tabs.active().camera;
        let (next, cancelled_placement) = match gesture {
            Gesture::Start => {
                let cancelled = self.interrupt_gesture();
                self.gestures.pan_start = Some(camera);
                return !cancelled && !dismissed_tip;
            }
            Gesture::Drag(x, y) => {
                let Some(start) = self.gestures.pan_start else {
                    return false;
                };
                (start.pan(x, y), false)
            }
            Gesture::Pan(x, y) => (camera.pan(x, y), self.interrupt_gesture()),
            Gesture::Zoom(p, factor) => (camera.zoom_at(p, factor), self.interrupt_gesture()),
        };
        self.move_camera(id, next);
        // Popovers clamp or flip at viewport edges, so reproject them at the
        // new scale instead of stretching them with the overscanned canvas.
        if !cancelled_placement
            && !dismissed_tip
            && !self.drafting()
            && self.gestures.info.is_none()
            && self.feedback.hovered.is_none()
            && self.motion.update(self.base, next, size)
        {
            // Rune transforms the existing tree without calling view.
            let mut demand = self.demand.borrow_mut();
            if !demand.visible.is_empty()
                && (next.scale() != camera.scale() || demand.needs_reorder())
                && let Some(entry) = self.library.entry(id)
            {
                demand.submit(self, entry, size);
            }
            return true;
        }
        self.reset_motion();
        false
    }
}
