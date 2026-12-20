use super::{Desktop, Route};
use alloc::{format, string::String};
use hoop_design::{
    Cx, Theme, Tile,
    board::{Board, PAD},
    chrome::{Chrome, Home, Page, ProjectList, ProjectRow},
};

impl Desktop {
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
                            following: entry.activity().follow,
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
