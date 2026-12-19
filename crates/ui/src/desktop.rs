use crate::Previews;
use core::cell::Cell;
use hoop_core::{FrameId,library::Entry};
use hoop_design::{Preview,Waker};
mod feedback;
pub type Update = Box<dyn FnOnce(&mut Desktop)>;
use alloc::{boxed::Box, collections::BTreeMap, format, string::String};
use hoop_core::library::{Change, Details, LOCAL_USER, Library, Sort};
use hoop_core::{Camera, Command, ProjectId, ThreadId};
use hoop_design::{
    Cx, Theme, Tile,
    board::{Board, CommentRow, Gesture, Motion, Navigation, PAD},
    chrome::{Action, Chrome, Controls, Home, Page, ProjectRow, TextEdit},
};

pub trait Host {
    fn now(&self)->i64;
    fn date(&self,unix:i64)->String;
    fn time(&self,unix:i64)->String;
    fn start(&mut self,wake:Waker);
    fn poll(&mut self)->Option<Update>;
    fn request(&self,entry:&Entry,id:FrameId);
    fn save(&mut self, change: Change);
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
    pub library: Library,
    host: Box<dyn Host>,
    route: Route,
    return_to: Route,
    panels: BTreeMap<ProjectId, bool>,
    search: TextEdit,
    name: TextEdit,
    sort: Sort,
    menu: bool,
    comments: bool,
    base: Camera,
    drag: Camera,
    motion: Motion,
    feedback:feedback::Feedback,
    size:Cell<(f32,f32)>,
    versions:BTreeMap<FrameId,(u64,bool)>,
    previews: Previews,
    themes: [Theme; 2],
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
            route,
            return_to: Route::Home,
            panels: BTreeMap::new(),
            search: TextEdit::new(""),
            name: TextEdit::new(""),
            sort: Sort::Newest,
            menu: false,
            comments: false,
            base: Camera::default(),
            drag: Camera::default(),
            motion: Motion::default(),
            feedback:Default::default(),
            size: Cell::new((1080.,800.)),
            versions:Default::default(),
            previews: Previews::default(),
            themes: [Theme::new(false), Theme::new(true)],
        }
    }

    pub fn start(&mut self,wake:Waker){ self.host.start(wake); }

    pub fn poll(&mut self)->bool{
        let mut changed=false;
        while let Some(update)=self.host.poll(){
            update(self);
            changed=true;
        }
        changed
    }

    pub fn agent_update(&mut self, apply:impl FnOnce(&mut Library, &mut dyn Host)->Option<FrameId>){
        let previous=match self.route {
            Route::Canvas(id)=>self.library.entry(id).map(|e|e.camera),
            _=>None,
        };
        let focus=apply(&mut self.library,self.host.as_mut());
        if self.route==Route::Welcome && self.library.users.contains_key(&LOCAL_USER){
            self.route=Route::Home;
            self.name=TextEdit::new("");
        }
        if let Route::Canvas(id)=self.route && let Some(e)=self.library.entry(id)
           && previous!=Some(e.camera) {
            self.motion.reset();
            self.base=e.camera;
        }
        if let Some(frame)=focus{
            if self.route!=Route::Canvas(frame.project){self.act(Action::Open(frame.project));}
            self.focus_frame(frame,self.available(self.size.get()));
        }
    }

    pub fn preview_ready(&mut self,id:FrameId,iteration:u64,preview:Option<Preview>){
        if self.library.entry(id.project).and_then(|e|e.meta(id)).is_some_and(|m|m.iteration==iteration){
            let loaded=preview.is_some_and(|p|self.previews.insert(id,p,128*1024*1024));
            self.versions.insert(id,(iteration,loaded));
        }
    }

    fn preview(&self,entry:&Entry,id:FrameId)->Option<&Preview>{
        let meta=entry.meta(id)?;
        if let Some(&(iteration,loaded))=self.versions.get(&id) && iteration==meta.iteration{
            if !loaded{return None}
            if let Some(image)=self.previews.get(id){return Some(image)}
        }
        self.host.request(entry,id);
        None
    }

    pub fn route(&self) -> Route {
        self.route
    }

    pub fn view(&self, cx: &mut Cx<Self>) -> Page {
        let size = cx.window_size();
        self.size.set(size);
        let dark = self.library.appearance.dark(cx.system_dark());
        let chrome = Chrome::new(dark);
        match self.route {
            Route::Welcome => chrome.welcome::<Self>(size, &self.name),
            Route::Settings => chrome.settings::<Self>(size, self.library.appearance),
            Route::New => chrome.new_project::<Self>(size, &self.name),
            Route::Canvas(id) => {
                if let Some(entry) = self.library.entry(id) {
                    let theme = &self.themes[usize::from(dark)];
                    let mut surface = theme.surface();
                    let padded = self.base.pan(PAD.into(), PAD.into());
                    if let Ok(viewport) =
                        padded.viewport((size.0 + 2. * PAD).into(), (size.1 + 2. * PAD).into())
                    {
                        for (frame, rect) in entry.project.scene().visible(viewport) {
                            let tile = Tile {
                                key: format!("frame-{}-{}", id.0, frame.number),
                                label: entry.project.frame_name(frame).unwrap_or_default().into(),
                                rect,
                                selected: entry.project.selected() == Some(frame),
                                preview:self.preview(entry,frame),
                            };
                            surface = surface.tile(tile, move |s: &mut Self| {
                                if let Some(e) =
                                    s.library.projects.iter_mut().find(|e| e.project.id() == id)
                                {
                                    let _ = e.project.execute(Command::Select(frame));
                                }
                            });
                        }
                    }
                    return chrome.board::<Self>(
                        Board {
                            name: &entry.details.name,
                            size,
                            motion: &self.motion,
                            sidebar: self.comments,
                        },
                        surface,
                        entry.comments.iter().map(|c| CommentRow {
                            frame_name: entry.project.frame_name(c.frame).unwrap_or_default(),
                            body: &c.text,
                            author: c.author.and_then(|id| {
                                self.library
                                    .users
                                    .get(&id)
                                    .map(|user| (id, user.name.as_str(), user.initials.as_str()))
                            }),
                        }),
                    );
                }
                self.home(chrome, size)
            }
            Route::Home => self.home(chrome, size),
        }
    }

    fn home(&self, chrome: Chrome, size: (f32, f32)) -> Page {
        let rows = self.library.search(&self.search.text, self.sort);
        chrome.home::<Self>(
            size,
            Home {
                search: &self.search,
                sort: self.sort,
                menu: self.menu,
                empty: self.library.projects.is_empty(),
            },
            rows.into_iter().map(|e| ProjectRow {
                id: e.project.id(),
                name: &e.details.name,
                date: &e.details.date,
                provider: e.details.provider,
            }),
        )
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
        if matches!(action,Action::Open(_)|Action::Back|Action::Settings) {
            self.cancel_draft();
        }
        let menu = self.menu;
        self.menu = false;
        match action {
            Action::Open(id) => {
                if let Some(e) = self.library.entry(id) {
                    self.route = Route::Canvas(id);
                    self.base = e.camera;
                    self.motion.reset();
                    self.comments = self.panels.get(&id).copied().unwrap_or(false);
                }
            }
            Action::Back => {
                self.route = if self.route == Route::Settings {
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
            Action::Register | Action::CloseMenu => {}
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
            Action::Comments => {
                if let Route::Canvas(id) = self.route {
                    self.comments = !self.comments;
                    self.panels.insert(id, self.comments);
                }
            }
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
        let next = match gesture {
            Gesture::Start => {
                self.drag = e.camera;
                return true;
            }
            Gesture::Drag(x, y) => self.drag.pan(x, y),
            Gesture::Pan(x, y) => e.camera.pan(x, y),
            Gesture::Zoom(p, factor) => e.camera.zoom_at(p, factor),
        };
        if e.camera != next
            && let Some(change) = self.library.move_camera(id, next)
        {
            self.host.save(change);
        }
        if self.motion.update(self.base, next, size) {
            return true;
        }
        self.base = next;
        false
    }
}
