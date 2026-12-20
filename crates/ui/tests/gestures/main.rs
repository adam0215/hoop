//! Exercise real hit testing, drag capture and the desktop change sink.
use hoop_core::{
    Bounds, Camera, CanvasPoint, CommentId, FrameId, FramePoint, Iteration, ProjectId, ScreenPoint,
    TabId,
    library::{Change, Details, Edit, Entry, Library},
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
    fn clear_visible(&self) {
        self.1.borrow_mut().clear();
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
            thread: None,
            created: 1,
            date: self.date(1),
        }
    }
}

fn canvas(host: &Recorder) -> Result<Runtime<Desktop>, &'static str> {
    let mut library = Library::default();
    library.register("Alma");
    library.add(host.local_details("Samples".into()));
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
    let body = rt.presented("frame-1-0").ok_or("body")?.0;
    let outline = rt.presented("frame-1-0-outline").ok_or("outline")?.0;
    assert_eq!(&body[..2], &[200., 200.]);
    assert_eq!(
        outline,
        [body[0] - 2., body[1] - 2., body[2] + 4., body[3] + 4.]
    );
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
    assert!(rt.find("frame-1-0-info").is_none());
    rt.click("frame-1-0-more");
    rt.frame(0.016);
    rt.click("frame-1-0-info");
    rt.frame(0.016);
    assert!(rt.find("frame-details").is_some());
    rt.click("frame-1-0-more");
    rt.frame(0.016);
    assert!(rt.find("frame-details").is_none());
    rt.key(rune::KeyEvent {
        key: rune::Key::Escape,
        mods: Default::default(),
    });
    rt.frame(0.016);
    rt.pointer_down(60., 600.);
    rt.pointer_up(60., 600.);
    rt.frame(0.016);
    assert_eq!(rt.state.library.projects[0].project.selected(), None);
    assert_eq!(
        rt.presented("frame-1-0-outline").ok_or("outline")?.0[2],
        202.
    );
    Ok(())
}

#[test]
fn panning_preserves_selection_even_when_returning_to_the_start() -> Result<(), &'static str> {
    let mut rt = canvas(&Recorder::default())?;
    rt.click("frame-1-0-title");
    let selected = rt.state.library.projects[0].project.selected();
    assert!(selected.is_some());
    for (x, y) in [(60., 600.), (140., 200.)] {
        rt.update(|s, _| s.space(y < 300.));
        rt.pointer_down(x, y);
        rt.pointer_move(x + 40., y);
        rt.frame(0.016);
        assert_eq!(
            rt.state.library.tabs.active().camera,
            Camera::default().pan(40., 0.)
        );
        rt.pointer_up(x, y);
        rt.frame(0.016);
        assert_eq!(rt.state.library.projects[0].project.selected(), selected);
        assert_eq!(rt.state.library.tabs.active().camera, Camera::default());
    }
    Ok(())
}

#[test]
fn captured_frame_drag_cannot_continue_in_a_duplicate_tab() -> Result<(), &'static str> {
    use hoop_core::tabs::Command;
    for space in [true, false] {
        let mut rt = canvas(&Recorder::default())?;
        rt.update(|s, _| {
            s.agent_update(|lib, _| {
                assert!(hoop_mcp::tab(lib, Command::New(Some(ProjectId(1)))).is_ok())
            });
            s.space(space);
        });
        rt.frame(0.016);
        rt.pointer_down(140., 200.);
        rt.pointer_move(155., 215.);
        rt.frame(0.016);
        rt.update(|s, _| {
            s.agent_update(|lib, _| assert!(hoop_mcp::tab(lib, Command::Select(TabId(1))).is_ok()))
        });
        rt.frame(0.016);
        rt.pointer_move(165., 225.);
        rt.pointer_up(180., 240.);
        rt.frame(0.016);
        assert!(rt.find("comment-input").is_none());
        assert_eq!(rt.state.library.tabs.active().camera, Camera::default());
    }
    Ok(())
}

#[test]
fn remote_camera_change_cancels_an_unfinished_area_selection() -> Result<(), &'static str> {
    let mut rt = canvas(&Recorder::default())?;
    rt.pointer_down(140., 200.);
    rt.pointer_move(210., 280.);
    rt.frame(0.016);
    assert!(rt.find("draft-area").is_some());
    rt.update(|s, _| {
        s.agent_update(|lib, _| {
            hoop_mcp::set_camera(lib, ProjectId(1), Camera::default().pan(20., 0.));
        })
    });
    rt.pointer_up(210., 280.);
    rt.frame(0.016);
    assert!(rt.find("draft-area").is_none());
    assert!(rt.find("comment-input").is_none());
    Ok(())
}

#[test]
fn frame_details_follow_the_first_zoom_frame_without_scaling() -> Result<(), &'static str> {
    let mut rt = canvas(&Recorder::default())?;
    rt.wheel_event(WheelEvent::new(30., 10.).precise(true).at(180., 250.));
    rt.frame(0.016);
    assert!(rt.find("frame-1-0-info").is_none());
    rt.click("frame-1-0-more");
    rt.frame(0.016);
    rt.click("frame-1-0-info");
    rt.frame(0.016);
    let before = rt.presented("frame-details").ok_or("details")?.0;
    // A small zoom stays inside the live transform's overscan.
    rt.magnify_event(MagnifyEvent::new(0.125).at(80., 100.));
    rt.frame(0.016);
    let after = rt.presented("frame-details").ok_or("details after zoom")?.0;
    let body = rt.presented("frame-1-0").ok_or("body")?.0;
    assert_eq!(&after[2..], &before[2..]);
    assert!(after[0] > before[0]);
    assert_eq!(after[0] + after[2], body[0] + body[2]);
    assert_eq!(after[1], body[1] + 4.);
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
            library.add(host.local_details("New project".into()));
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
fn stale_pan_events_do_not_override_agent_navigation() -> Result<(), &'static str> {
    use hoop_core::library::Destination;
    use hoop_design::board::{Gesture, Navigation};
    let host = Recorder::default();
    let mut rt = canvas(&host)?;
    let size = (900., 720.);
    let first = ProjectId(1);
    let second = ProjectId(2);
    let remote = Camera::default().pan(120., -80.);
    let s = &mut rt.state;
    s.navigate(Gesture::Start, size);
    s.agent_update(|lib, host| {
        lib.add(host.local_details("Other".into()));
        lib.move_camera(first, remote);
    });
    s.navigate(Gesture::Drag(40., 40.), size);
    assert_eq!(s.library.entry(first).ok_or("first")?.camera, remote);
    s.navigate(Gesture::Start, size);
    s.show_destination(Destination::Project(second))?;
    s.navigate(Gesture::Drag(60., 60.), size);
    assert_eq!(
        s.library.entry(second).ok_or("second")?.camera,
        Camera::default()
    );
    assert!(
        matches!(host.0.take().as_slice(), [Change::Tabs(t)] if t.slots[0].project == Some(second))
    );
    s.show_destination(Destination::Project(first))?;
    assert!(
        matches!(host.0.take().as_slice(), [Change::Tabs(t)] if t.slots[0].project == Some(first))
    );
    s.navigate(Gesture::Start, size);
    s.show_destination(Destination::Frame(FrameId {
        project: first,
        number: 0,
    }))?;
    s.navigate(Gesture::Drag(60., 60.), size);
    assert!(s.tick_gestures(1.));
    assert!(s.tick_gestures(1.4));
    assert!(!s.tick_gestures(1.5));
    let end = s.library.entry(first).ok_or("first")?.camera;
    assert_ne!(end, remote);
    assert!(matches!(host.0.borrow().as_slice(),[Change::Camera(id,c)] if *id==first && *c==end));
    Ok(())
}

mod feedback;
mod movement;
mod previews;
mod tabs;
mod viewport;
