//! Exercise real hit testing, drag capture and the desktop change sink.
use hoop_core::{
    Bounds, Camera, CanvasPoint, FrameId, ProjectId, ScreenPoint, ThreadId,
    library::{Change, Details, Edit, Entry, Library, Provider},
};
use hoop_design::chrome::{Action, Controls};
use hoop_ui::desktop::{Desktop, Host, PreviewRequest, Update};
use rune::{Env, MagnifyEvent, Runtime, WheelEvent};
use std::{cell::RefCell, rc::Rc};

#[derive(Default, Clone)]
struct Recorder(Rc<RefCell<Vec<Change>>>, Rc<RefCell<Vec<PreviewRequest>>>);

impl Host for Recorder {
    fn start(&mut self, _: rune::Waker) {}
    fn poll(&mut self) -> Option<Update> {
        None
    }
    fn request(&self, _: &Entry, request: PreviewRequest) {
        self.1.borrow_mut().push(request);
    }
    fn now(&self) -> i64 {
        1
    }
    fn date(&self, _: i64) -> String {
        "Today".into()
    }
    fn time(&self, _: i64) -> String {
        "15:00".into()
    }
    fn save(&mut self, change: Change) {
        self.0.borrow_mut().push(change);
    }
    fn local_details(&self, name: String) -> Details {
        Details {
            name,
            provider: Provider::Local,
            external_thread: String::new(),
            created: 1,
            date: self.date(1),
        }
    }
}

fn canvas(host: &Recorder) -> Result<Runtime<Desktop>, &'static str> {
    let mut library = Library::default();
    library.register("Alma");
    library.add(host.local_details("Samples".into()), ThreadId(0));
    let mut edits = Vec::new();
    for (x, y) in [(100., 140.), (400., 200.)] {
        let bounds = Bounds::new(CanvasPoint { x, y }, 200., 300.).map_err(|_| "bounds")?;
        edits.push(Edit::Create {
            name: "Sample".into(),
            bounds,
            content: String::new(),
        });
    }
    library
        .commit(ProjectId(1), edits, "Alternatives", 1)
        .ok_or("commit")?;
    let mut desktop = Desktop::new(library, Box::new(host.clone()));
    desktop.act(Action::Open(ProjectId(1)));
    assert!(matches!(host.0.take().as_slice(), [Change::Tabs(_)]));
    let mut runtime = Runtime::new(
        desktop,
        |s, cx| s.view(cx).into(),
        (900., 720.),
        Env::new(true, 1.),
    );
    runtime.frame(0.);
    Ok(runtime)
}

#[test]
fn title_drag_snaps_and_persists_once_on_release() -> Result<(), &'static str> {
    let host = Recorder::default();
    let mut rt = canvas(&host)?;
    let id = FrameId {
        project: ProjectId(1),
        number: 0,
    };
    rt.pointer_down(125., 116.);
    rt.frame(0.016);
    rt.pointer_move(222., 173.);
    rt.frame(0.016);
    assert!(host.0.borrow().is_empty());
    let origin = CanvasPoint { x: 200., y: 200. };
    let project = &rt.state.library.entry(id.project).ok_or("entry")?.project;
    assert_eq!(project.selected(), Some(id));
    assert_eq!(
        project.frame(id).ok_or("frame")?.bounds.geometry().0,
        CanvasPoint { x: 100., y: 140. }
    );
    assert_eq!(rt.find("frame-1-0"), Some((300., 350.)));
    rt.pointer_up(222., 173.);
    rt.frame(0.016);
    assert!(
        matches!(host.0.borrow().as_slice(),[Change::Move(frame,p)] if *frame==id && *p==origin)
    );
    let persisted = rt
        .state
        .library
        .entry(id.project)
        .and_then(|e| e.project.frame(id))
        .ok_or("frame")?;
    assert_eq!(persisted.bounds.geometry().0, origin);
    rt.click("frame-1-0-favorite");
    rt.frame(0.016);
    assert!(
        rt.state
            .library
            .entry(id.project)
            .and_then(|e| e.meta(id))
            .is_some_and(|m| m.favorite)
    );
    rt.click("frame-1-0-info");
    rt.frame(0.016);
    assert!(rt.find("frame-details").is_some());
    rt.click("frame-1-0-info");
    rt.frame(0.016);
    assert!(rt.find("frame-details").is_none());
    Ok(())
}

#[test]
fn hand_over_preview_and_pointer_centered_native_zoom() -> Result<(), &'static str> {
    let mut rt = canvas(&Recorder::default())?;
    let camera = |rt: &Runtime<Desktop>| {
        rt.state
            .library
            .entry(ProjectId(1))
            .map(|e| e.camera)
            .ok_or("entry")
    };
    rt.update(|s, _| s.space(true));
    rt.frame(0.016);
    rt.pointer_down(140., 200.);
    rt.pointer_move(190., 220.);
    rt.pointer_up(190., 220.);
    rt.frame(0.016);
    assert_eq!(camera(&rt)?, Camera::default().pan(50., 20.));
    rt.update(|s, _| s.space(false));
    rt.wheel_event(WheelEvent::new(4., 12.).precise(true).at(180., 250.));
    rt.frame(0.016);
    assert_eq!(camera(&rt)?, Camera::default().pan(54., 32.));
    let pointer = ScreenPoint { x: 180., y: 250. };
    let target = camera(&rt)?.to_canvas(pointer);
    rt.magnify_event(MagnifyEvent::new(0.5).at(180., 250.));
    rt.frame(0.016);
    assert_eq!(camera(&rt)?.scale(), 1.5);
    assert_eq!(camera(&rt)?.to_canvas(pointer), target);
    Ok(())
}

#[test]
fn feedback_moves_between_board_and_panel_without_changing_shortcuts_while_typing()
-> Result<(), &'static str> {
    use rune::{Key, KeyEvent};
    let host = Recorder::default();
    let mut rt = canvas(&host)?;
    rt.update(|s, _| {
        assert!(s.shortcut("b", true));
    });
    rt.frame(0.016);
    for (start, x, y) in [(200., 200., 180.), (150., 240., 240.)] {
        rt.pointer_down(start, 180.);
        rt.frame(0.016);
        rt.pointer_move(x, y);
        rt.frame(0.016);
        rt.pointer_up(x, y);
        rt.frame(0.016);
        assert!(rt.find("comment-input").is_some());
        rt.update(|s, _| assert!(!s.shortcut("c", true)));
        rt.key(KeyEvent {
            key: Key::Text("Consider more contrast".into()),
            mods: Default::default(),
        });
        rt.frame(0.016);
        rt.key(KeyEvent {
            key: Key::Enter,
            mods: Default::default(),
        });
        rt.frame(0.016);
    }
    let comments = &rt
        .state
        .library
        .entry(ProjectId(1))
        .ok_or("missing")?
        .comments;
    assert_eq!(comments.len(), 2);
    assert_eq!(comments[0].area, None);
    assert_eq!(comments[1].area, Some((90., 60.)));
    assert_eq!(comments[1].point, CanvasPoint { x: 50., y: 40. });
    assert!(rt.find("comment-2").is_some() && rt.find("pin-2").is_some());
    rt.update(|s, _| assert!(s.shortcut("c", true)));
    rt.frame(0.016);
    assert!(rt.find("comment-2").is_some() && rt.find("pin-2").is_none());
    rt.update(|s, _| {
        s.agent_update(|library, host| {
            if let Some(change) = library.solve(2, true) {
                host.save(change);
            }
        })
    });
    rt.frame(0.016);
    assert!(
        rt.state
            .library
            .entry(ProjectId(1))
            .ok_or("missing")?
            .comments[1]
            .solved
    );
    Ok(())
}

#[test]
fn three_large_visible_frames_settle_without_requesting_each_other_again()
-> Result<(), &'static str> {
    let host = Recorder::default();
    let mut library = Library::default();
    library.register("Alma");
    library.add(host.local_details("Samples".into()), ThreadId(0));
    let project = ProjectId(1);
    let mut edits = Vec::new();
    for x in [0., 4200., 8400.] {
        edits.push(Edit::Create {
            name: "Poster".into(),
            bounds: Bounds::new(CanvasPoint { x, y: 1200. }, 4096., 4096.).map_err(|_| "bounds")?,
            content: String::new(),
        });
    }
    library
        .commit(project, edits, "Posters", 1)
        .ok_or("commit")?;
    let camera = Camera::default().zoom_at(ScreenPoint { x: 0., y: 0. }, 0.0625);
    library.move_camera(project, camera);
    let mut desktop = Desktop::new(library, Box::new(host.clone()));
    desktop.act(Action::Open(project));
    let mut rt = Runtime::new(
        desktop,
        |s, cx| s.view(cx).into(),
        (900., 720.),
        Env::new(true, 1.),
    );
    rt.frame(0.);
    let requests = host.1.take();
    assert_eq!(requests.len(), 3);
    for request in requests {
        let (w, h) = request.target;
        assert_eq!((w, h), (2048, 2048));
        let preview = hoop_design::Preview::from_rgba(w, h, vec![0; (w * h * 4) as usize]);
        rt.update(|s, _| s.preview_ready(request, preview));
    }
    rt.frame(0.016);
    assert!(host.1.borrow().is_empty());
    // Zooming in should request the original resolution for the remaining frame.
    rt.update(|s, _| {
        s.agent_update(|library, _| {
            library.move_camera(project, Camera::default().pan(0., -1200.));
        });
    });
    rt.frame(0.016);
    assert!(matches!(host.1.borrow().as_slice(), [request] if request.target == (4096,4096)));
    Ok(())
}

#[test]
fn settings_aborts_preview_and_keeps_attached_comments_with_the_frame() -> Result<(), &'static str>
{
    let host = Recorder::default();
    let mut rt = canvas(&host)?;
    let id = FrameId {
        project: ProjectId(1),
        number: 0,
    };
    rt.update(|s, _| {
        s.library
            .comment(id, CanvasPoint { x: 50., y: 100. }, None, "Point", 1);
    });
    rt.frame(0.016);
    let pin = rt.find("pin-1").ok_or("pin")?;
    rt.pointer_down(125., 116.);
    rt.frame(0.016);
    rt.pointer_move(222., 173.);
    rt.frame(0.016);
    assert_eq!(rt.find("pin-1"), Some((pin.0 + 100., pin.1 + 60.)));
    rt.update(|s, _| s.act(Action::Settings));
    rt.frame(0.016);
    rt.pointer_up(222., 173.);
    rt.update(|s, _| s.act(Action::Back));
    rt.frame(0.016);
    rt.settle_all();
    rt.frame(0.016);
    assert_eq!(rt.find("frame-1-0"), Some((200., 290.)));
    assert_eq!(rt.find("pin-1"), Some(pin));
    assert!(host.0.borrow().is_empty());
    Ok(())
}

#[test]
fn agent_geometry_commit_during_drag_survives_release() -> Result<(), &'static str> {
    let host = Recorder::default();
    let mut rt = canvas(&host)?;
    let id = FrameId {
        project: ProjectId(1),
        number: 0,
    };
    let next = Bounds::new(CanvasPoint { x: 150., y: 230. }, 250., 300.).map_err(|_| "bounds")?;
    rt.pointer_down(125., 116.);
    rt.frame(0.016);
    rt.pointer_move(222., 173.);
    rt.frame(0.016);
    rt.update(|s, _| {
        s.agent_update(|library, host| {
            let edit = Edit::Update {
                id,
                name: None,
                bounds: Some(next),
                content: None,
            };
            if let Some(change) = library.commit(id.project, vec![edit], "Resize", 2) {
                host.save(change);
            }
        })
    });
    rt.frame(0.016);
    rt.settle_all();
    rt.frame(0.016);
    assert_eq!(rt.find("frame-1-0"), Some((275., 380.)));
    rt.pointer_move(235., 198.);
    rt.pointer_up(235., 198.);
    rt.frame(0.016);
    rt.settle_all();
    rt.frame(0.016);
    assert_eq!(rt.find("frame-1-0"), Some((275., 380.)));
    assert!(matches!(host.0.borrow().as_slice(), [Change::Commit(_)]));
    Ok(())
}

#[test]
fn agent_opens_empty_projects_without_losing_camera_panels_or_drafts() -> Result<(), &'static str> {
    use hoop_core::library::Destination;
    use hoop_ui::desktop::Route;
    let host = Recorder::default();
    let mut rt = canvas(&host)?;
    let first = ProjectId(1);
    let empty = ProjectId(2);
    let camera = Camera::default().pan(120., -80.);
    rt.update(|s, _| {
        s.act(Action::Comments);
        s.agent_update(|library, host| {
            library.add(host.local_details("New project".into()), ThreadId(0));
            library.move_camera(empty, camera);
        });
    });
    rt.frame(0.016);
    assert!(rt.find("comments-panel").is_some());
    rt.update(|s, _| {
        assert_eq!(s.show_destination(Destination::Project(empty)), Ok(()));
    });
    rt.frame(0.016);
    assert_eq!(rt.state.route(), Route::Canvas(empty));
    assert_eq!(
        rt.state.library.entry(empty).map(|e| e.camera),
        Some(camera)
    );
    assert!(rt.find("comments-panel").is_none());
    rt.update(|s, _| {
        s.act(Action::Settings);
        assert!(s.show_destination(Destination::Project(first)).is_ok());
    });
    rt.frame(0.016);
    assert!(rt.find("comments-panel").is_some());
    rt.update(|s, _| {
        s.act(Action::Back);
        s.act(Action::New);
        s.name().text = "Unfinished title".into();
        assert!(s.show_destination(Destination::Project(first)).is_err());
        s.act(Action::Settings);
        assert!(s.show_destination(Destination::Project(first)).is_err());
        assert_eq!(s.route(), Route::Settings);
        s.act(Action::Back);
        assert_eq!(s.name().text, "Unfinished title");
    });
    assert_eq!(rt.state.route(), Route::New);
    Ok(())
}

#[test]
fn tab_bar_overflow_drag_close_and_agent_selection() -> Result<(), &'static str> {
    use hoop_core::tabs::Command;
    use hoop_ui::desktop::Route;
    let host = Recorder::default();
    let mut rt = canvas(&host)?;
    for n in 2..=8 {
        rt.click("add-tab");
        rt.frame(n as f64 * 0.02);
        assert_eq!(rt.state.library.tabs.active().id, n);
    }
    assert_eq!(rt.state.route(), Route::Home);
    assert!(rt.find("tab-1").is_some());
    assert!(rt.find("tab-8").is_some());
    rt.click("tab-overflow");
    rt.frame(0.2);
    let hidden = rt.state.library.tabs.displayed(6).id;
    let key = format!("hidden-tab-{hidden}");
    assert!(rt.find(&key).is_some());
    rt.click(&key);
    rt.frame(0.22);
    assert_eq!(rt.state.library.tabs.active().id, hidden);
    assert_eq!(rt.state.library.tabs.slots()[4].id, hidden);
    let (x, y) = rt.find("tab-1").ok_or("first tab")?;
    let (end, _) = rt.find("tab-3").ok_or("third tab")?;
    rt.pointer_down(x, y);
    rt.pointer_move(end, y);
    rt.frame(0.24);
    rt.pointer_up(end, y);
    rt.frame(0.26);
    assert_eq!(rt.state.library.tabs.slots()[2].id, 1);
    rt.update(|s, _| {
        s.agent_update(|lib, _| assert!(hoop_mcp::tab(lib, Command::Select(1)).is_ok()))
    });
    rt.frame(0.28);
    assert_eq!(rt.state.route(), Route::Canvas(ProjectId(1)));
    rt.click("close-tab-1");
    rt.frame(0.30);
    assert_eq!(rt.state.route(), Route::Home);
    assert_eq!(rt.state.library.tabs.slots().len(), 7);
    assert!(rt.state.library.entry(ProjectId(1)).is_some());
    Ok(())
}

#[test]
fn hover_wakes_a_cold_project_without_navigating() -> Result<(), &'static str> {
    use hoop_core::tabs::Command;
    let host = Recorder::default();
    let mut rt = canvas(&host)?;
    rt.update(|s, _| {
        for i in 2..=4 {
            s.agent_update(|lib, h| {
                lib.add(h.local_details(format!("Paper {i}")), ThreadId(0));
                assert!(hoop_mcp::tab(lib, Command::New(Some(ProjectId(i)))).is_ok());
            });
        }
    });
    rt.frame(0.02);
    assert!(!rt.state.library.tabs.warm(ProjectId(1)));
    host.1.take();
    let (x, y) = rt.find("tab-1").ok_or("first tab")?;
    rt.pointer_move(x, y);
    rt.frame(0.04);
    assert_eq!(host.1.borrow().len(), 2);
    assert!(rt.state.library.tabs.warm(ProjectId(1)));
    assert_eq!(rt.state.library.tabs.active().project, Some(ProjectId(4)));
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.06);
    assert_eq!(rt.state.library.tabs.active().id, 1);
    Ok(())
}

#[test]
fn titlebar_reserves_the_traffic_lights_and_shares_their_center() -> Result<(), &'static str> {
    let mut rt = canvas(&Recorder::default())?;
    rt.set_titlebar_inset(76.);
    rt.frame(0.016);
    rt.settle_all();
    rt.frame(0.016);
    let (x, y) = rt.find("slot-1").ok_or("tab slot")?;
    assert_eq!(x - 70., 76. + 8.);
    assert_eq!(y, hoop_design::tabs::HEIGHT / 2.);
    assert_eq!(rt.find("tab-1").map(|(_, y)| y), Some(y));
    assert_eq!(rt.find("add-tab").map(|(_, y)| y), Some(y));
    Ok(())
}

#[test]
fn tab_title_reclaims_close_button_space_on_leave() -> Result<(), &'static str> {
    let mut rt = canvas(&Recorder::default())?;
    let (x, y) = rt.find("slot-1").ok_or("tab slot")?;
    assert_eq!(x - 70., 6.);
    assert!(rt.find("close-tab-1").is_none());
    let title_width = rt.presented("tab-1").ok_or("title")?.0[2];
    rt.pointer_move(x, y);
    rt.frame(0.016);
    rt.settle_all();
    rt.frame(0.016);
    assert!(rt.find("close-tab-1").is_some());
    assert!(rt.presented("tab-1").ok_or("hovered title")?.0[2] < title_width);
    rt.pointer_move(x, 100.);
    rt.frame(0.016);
    rt.settle_all();
    rt.frame(0.016);
    assert!(rt.find("close-tab-1").is_none());
    assert_eq!(rt.presented("tab-1").ok_or("title")?.0[2], title_width);
    Ok(())
}
