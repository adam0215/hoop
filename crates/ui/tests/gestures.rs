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
        rt.update(|s, _| assert!(s.nudge(hoop_ui::desktop::Arrow::Right, true, 0.).is_none()));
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
    assert_eq!(comments[1].point, FramePoint { x: 50., y: 40. });
    assert!(rt.find("comment-2").is_some() && rt.find("pin-2").is_some());
    rt.update(|s, _| assert!(s.shortcut("c", true)));
    rt.frame(0.016);
    assert!(rt.find("comment-2").is_some() && rt.find("pin-2").is_none());
    rt.update(|s, _| {
        s.agent_update(|library, host| {
            if let Some(change) = library.solve(CommentId(2), true) {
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
    rt.update(|s, _| assert!(s.shortcut("c", true)));
    rt.frame(0.016);
    assert!(rt.find("pin-1").is_some());
    assert!(rt.find("pin-2").is_none());
    assert!(rt.find("comment-2").is_some());
    rt.click("comment-solve-2");
    rt.frame(0.016);
    assert!(rt.find("pin-2").is_some());
    Ok(())
}

#[test]
fn live_pan_and_zoom_reorder_missing_previews_without_a_rebuild() -> Result<(), &'static str> {
    use hoop_design::board::{Gesture, Navigation};
    let host = Recorder::default();
    let mut rt = canvas(&host)?;
    let order = || {
        host.1
            .take()
            .into_iter()
            .map(|r| r.id.number)
            .collect::<Vec<_>>()
    };
    let size = (900., 720.);
    assert_eq!(order(), [1, 0]);

    // Every gesture stays inside the retained surface. No frame() call
    // intervenes, so the view builder cannot reprioritize on our behalf.
    assert!(rt.state.navigate(Gesture::Pan(200., 0.), size));
    assert_eq!(order(), [0, 1]);
    assert!(rt.state.navigate(Gesture::Pan(-110., 0.), size));
    assert_eq!(order(), [1, 0]);
    assert!(
        rt.state
            .navigate(Gesture::Zoom(ScreenPoint { x: 0., y: 0. }, 1.1), size)
    );
    assert_eq!(order(), [0, 1]);
    Ok(())
}

#[test]
fn leaving_the_canvas_cancels_visible_requests_before_the_next_frame() -> Result<(), &'static str> {
    let host = Recorder::default();
    let mut rt = canvas(&host)?;
    assert_eq!(host.1.borrow().len(), 2);
    rt.state.act(Action::Back);
    assert!(host.1.borrow().is_empty());
    Ok(())
}

#[test]
fn provisional_pixels_stay_in_demand_until_validated() -> Result<(), &'static str> {
    let host = Recorder::default();
    let mut rt = canvas(&host)?;
    let request = host.1.take()[0];
    let (w, h) = request.target;
    let image =
        || hoop_design::Preview::from_rgba(w, h, vec![0; (w * h * 4) as usize]).ok_or("image");
    let provisional = image()?;
    rt.update(|s, _| assert!(s.preview_provisional(request, provisional)));
    rt.frame(0.016);
    assert!(host.1.take().contains(&request));

    let ready = image()?;
    rt.update(|s, _| assert!(s.preview_ready(request, Some(ready))));
    rt.frame(0.016);
    assert!(!host.1.take().contains(&request));
    assert!(!rt.state.preview_provisional(request, image()?));
    Ok(())
}

#[test]
fn three_large_visible_frames_settle_without_requesting_each_other_again()
-> Result<(), &'static str> {
    let host = Recorder::default();
    let mut library = Library::default();
    library.register("Alma");
    library.add(host.local_details("Samples".into()));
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
        assert_eq!((w, h), (512, 512));
        let preview = hoop_design::Preview::from_rgba(w, h, vec![0; (w * h * 4) as usize]);
        rt.update(|s, _| {
            assert!(s.preview_ready(request, preview));
        });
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
            .comment(id, FramePoint { x: 50., y: 100. }, None, "Point", 1);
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
fn keyboard_steps_are_exact_at_any_zoom_and_saved_without_committing() -> Result<(), &'static str> {
    use hoop_ui::desktop::Arrow;
    let host = Recorder::default();
    let mut rt = canvas(&host)?;
    let id = FrameId {
        project: ProjectId(1),
        number: 0,
    };
    rt.update(|s, _| assert_eq!(s.nudge(Arrow::Left, false, 0.), None));
    rt.pointer_down(125., 116.);
    rt.frame(0.016);
    rt.update(|s, _| assert_eq!(s.nudge(Arrow::Up, true, 0.), None));
    rt.pointer_up(125., 116.);
    rt.frame(0.016);
    rt.update(|s,_|{
        s.agent_update(|lib,_| {lib.move_camera(id.project, Camera::new(CanvasPoint{x:0.,y:0.},2.).unwrap_or_default());});
        for (dir,shift,x,y) in [
            (Arrow::Right,false,101.,140.),(Arrow::Down,true,101.,148.),
            (Arrow::Left,true,93.,148.),(Arrow::Up,false,93.,147.),
        ] {
            assert!(s.nudge(dir,shift,0.).is_some());
            assert!(matches!(host.0.borrow().last(),Some(Change::Move(frame,p)) if *frame==id && p.x==x && p.y==y));
        }
    });
    let entry = rt.state.library.entry(id.project).ok_or("missing")?;
    assert_eq!(entry.meta(id).ok_or("metadata")?.iteration, Iteration(1));
    assert_eq!(
        entry.project.frame(id).ok_or("frame")?.bounds.geometry().0,
        CanvasPoint { x: 93., y: 147. }
    );
    assert_eq!(host.0.borrow().len(), 4);
    Ok(())
}

#[test]
fn arrow_guides_require_exact_matches_and_expire_after_the_last_step() -> Result<(), &'static str> {
    use hoop_ui::desktop::Arrow;
    let host = Recorder::default();
    let mut rt = canvas(&host)?;
    let bounds = Bounds::new(CanvasPoint { x: 699., y: 200. }, 150., 300.).map_err(|_| "bounds")?;
    rt.update(|s, _| {
        let edit = Edit::Create {
            name: "Third".into(),
            bounds,
            content: String::new(),
        };
        assert!(
            s.library
                .commit(ProjectId(1), vec![edit], "Add third", 2)
                .is_some()
        );
    });
    rt.frame(0.016);
    rt.settle_all();
    rt.pointer_down(720., 176.);
    rt.frame(0.016);
    rt.pointer_up(720., 176.);
    rt.frame(0.016);
    for (time, dir, matched) in [
        (1., Arrow::Right, true),
        (1.2, Arrow::Left, false),
        (1.4, Arrow::Right, true),
    ] {
        rt.update(|s, tx| {
            assert!(s.nudge(dir, false, time).is_some());
            tx.instant();
        });
        rt.frame(0.016);
        assert!(rt.find("guide-y").is_some());
        for key in [
            "gap-x-0-start",
            "gap-x-0-value",
            "gap-x-1-band",
            "gap-x-1-value",
        ] {
            assert_eq!(rt.find(key).is_some(), matched, "{key}");
        }
        assert!(rt.find("gap-x-0-band").is_none());
    }
    rt.update(|s, _| assert!(!s.expire_guides(1.94)));
    rt.frame(0.016);
    assert!(rt.find("guide-y").is_some() && rt.find("gap-x-1-band").is_some());
    rt.update(|s, tx| {
        assert!(s.expire_guides(1.96));
        tx.instant();
    });
    rt.frame(0.016);
    assert!(rt.find("guide-y").is_none() && rt.find("gap-x-1-band").is_none());
    Ok(())
}

#[test]
fn draft_follows_agent_resizes_and_survives_settings() -> Result<(), &'static str> {
    use hoop_core::library::Destination;
    use rune::{Key, KeyEvent};
    let id = FrameId {
        project: ProjectId(1),
        number: 0,
    };
    for area in [false, true] {
        let host = Recorder::default();
        let mut rt = canvas(&host)?;
        let end = if area { (300., 440.) } else { (260., 380.) };
        rt.pointer_down(260., 380.);
        rt.frame(0.016);
        rt.pointer_move(end.0, end.1);
        rt.frame(0.016);
        rt.pointer_up(end.0, end.1);
        rt.frame(0.016);
        rt.key(KeyEvent {
            key: Key::Text("Keep my draft".into()),
            mods: Default::default(),
        });
        rt.frame(0.016);
        if area {
            rt.update(|s, _| s.act(Action::Settings));
            rt.frame(0.016);
        }
        let bounds =
            Bounds::new(CanvasPoint { x: 140., y: 100. }, 100., 150.).map_err(|_| "bounds")?;
        rt.update(|s, _| {
            s.agent_update(|lib, host| {
                let edit = Edit::Update {
                    id,
                    name: None,
                    content: None,
                    bounds: Some(bounds),
                };
                if let Some(change) = lib.commit(id.project, vec![edit], "Resize", 2) {
                    host.save(change);
                }
                lib.add(host.local_details("Second".into()));
            });
            assert!(
                s.show_destination(Destination::Project(ProjectId(2)))
                    .is_err()
            );
            if area {
                s.act(Action::Back);
            }
        });
        rt.frame(0.016);
        rt.settle_all();
        rt.frame(0.016);
        assert!(rt.find("comment-input").is_some());
        rt.key(KeyEvent {
            key: Key::Enter,
            mods: Default::default(),
        });
        rt.frame(0.016);
        let entry = rt.state.library.entry(id.project).ok_or("entry")?;
        let c = entry.comments.first().ok_or("missing comment")?;
        assert_eq!(c.text, "Keep my draft");
        assert_eq!(c.iteration, Iteration(1));
        assert_eq!(c.point, FramePoint { x: 80., y: 120. });
        assert_eq!(c.area, area.then_some((20., 30.)));
        assert!(matches!(host.0.borrow().last(), Some(Change::Comment(_))));
    }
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

#[test]
fn leaving_during_focus_saves_the_last_visible_camera_before_the_tab_change()
-> Result<(), &'static str> {
    use hoop_design::tabs::{Action as TabAction, Controls as TabControls};
    let host = Recorder::default();
    let mut rt = canvas(&host)?;
    let s = &mut rt.state;
    let project = ProjectId(1);
    s.focus_frame(FrameId { project, number: 0 }, (900., 720.));
    assert!(s.tick_gestures(1.));
    assert!(s.tick_gestures(1.12));
    let last = s.library.tabs.active().camera;
    assert_ne!(last, Camera::default());
    s.tab_action(TabAction::Home);
    assert!(!s.tick_gestures(1.5));
    assert!(matches!(host.0.take().as_slice(),
        [Change::Camera(id, c), Change::Tabs(session)]
        if *id == project && *c == last && session.slots[0].camera == last));
    s.act(Action::Open(project));
    assert_eq!(s.library.tabs.active().camera, last);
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
        assert_eq!(rt.state.library.tabs.active().id, TabId(n));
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
    assert_eq!(rt.state.library.tabs.slots()[2].id, TabId(1));
    rt.update(|s, _| {
        s.agent_update(|lib, _| assert!(hoop_mcp::tab(lib, Command::Select(TabId(1))).is_ok()))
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
                lib.add(h.local_details(format!("Paper {i}")));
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
    assert_eq!(rt.state.library.tabs.active().id, TabId(1));
    Ok(())
}

#[test]
fn titlebar_reserves_the_traffic_lights_and_shares_their_center() -> Result<(), &'static str> {
    let mut rt = canvas(&Recorder::default())?;
    rt.set_titlebar_inset(76.);
    rt.frame(0.016);
    rt.settle_all();
    rt.frame(0.016);
    let (x, y) = rt.find("projects-home").ok_or("projects button")?;
    assert_eq!(x - 14., 76. + 16.);
    assert_eq!(y, hoop_design::tabs::HEIGHT / 2.);
    assert_eq!(rt.find("tab-1").map(|(_, y)| y), Some(y));
    assert_eq!(rt.find("add-tab").map(|(_, y)| y), Some(y));
    Ok(())
}

#[test]
fn projects_icon_aligns_with_the_back_chevron_across_pages() -> Result<(), &'static str> {
    let mut rt = canvas(&Recorder::default())?;
    let center = rt.find("back").ok_or("back button")?.0;
    for action in [
        None,
        Some(Action::Back),
        Some(Action::New),
        Some(Action::Settings),
    ] {
        if let Some(action) = action {
            rt.update(|s, _| s.act(action));
            rt.frame(0.016);
            rt.settle_all();
            rt.frame(0.016);
        }
        assert_eq!(rt.find("projects-home").ok_or("home")?.0, center);
        assert!(rt.find("tab-1").is_some());
    }
    Ok(())
}

#[test]
fn tab_title_reclaims_close_button_space_on_leave() -> Result<(), &'static str> {
    let mut rt = canvas(&Recorder::default())?;
    let (x, y) = rt.find("slot-1").ok_or("first tab")?;
    assert_eq!(x - 70., 56.);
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

#[test]
fn tab_navigation_respects_drafts_and_returns_from_settings() -> Result<(), &'static str> {
    use hoop_core::tabs::Command;
    use hoop_design::tabs::{Action as TabAction, Controls as TabControls};
    use hoop_ui::desktop::Route;
    let host = Recorder::default();
    let mut rt = canvas(&host)?;
    let s = &mut rt.state;
    s.act(Action::Settings);
    s.agent_update(|lib, _| hoop_mcp::tab(lib, Command::Replace(TabId(1), Some(ProjectId(1)))))?;
    assert_eq!(s.route(), Route::Canvas(ProjectId(1)));
    s.tab_action(TabAction::Add);
    s.act(Action::New);
    s.name().text = "Work in progress".into();
    s.act(Action::Settings);
    s.tab_action(TabAction::Select(TabId(1)));
    assert_eq!(s.route(), Route::Settings);
    assert!(
        s.agent_update(|lib, _| hoop_mcp::tab(lib, Command::Close(TabId(2))))
            .is_err()
    );
    s.agent_update(|lib, _| hoop_mcp::tab(lib, Command::Move(TabId(1), 1)))?;
    s.act(Action::Back);
    assert_eq!(s.route(), Route::New);
    assert_eq!(s.name().text, "Work in progress");
    s.act(Action::Create);
    assert_eq!(s.route(), Route::Canvas(ProjectId(2)));
    assert_eq!(s.library.tabs.active().id, TabId(2));
    assert_eq!(s.library.tabs.slots()[0].project, Some(ProjectId(2)));
    Ok(())
}

#[test]
fn projects_button_preserves_tabs_and_new_tab_accepts_a_name_immediately()
-> Result<(), &'static str> {
    use rune::{Key, KeyEvent};
    let mut rt = canvas(&Recorder::default())?;
    rt.click("projects-home");
    rt.frame(0.016);
    assert_eq!(rt.state.library.tabs.active().id, TabId(0));
    assert_eq!(rt.state.library.tabs.slots().len(), 1);
    assert!(rt.find("tab-1").is_some());
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("Projects"))
    );
    rt.click("add-tab");
    rt.frame(0.016);
    assert_eq!(rt.state.library.tabs.active().id, TabId(2));
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("New Tab") && e.rect[1] > 36.)
    );
    let collapsed = rt.presented("project-creator").ok_or("creator")?.0;
    rt.click("new");
    rt.frame(0.016);
    assert!(
        !rt.elements()
            .iter()
            .any(|e| e.key.as_deref() == Some("new"))
    );
    assert!(
        !rt.elements()
            .iter()
            .any(|e| e.key.as_deref() == Some("create") && e.focusable)
    );
    rt.key(KeyEvent {
        key: Key::Text("Poster".into()),
        mods: Default::default(),
    });
    rt.frame(0.016);
    rt.settle_all();
    rt.frame(0.016);
    let expanded = rt.presented("project-creator").ok_or("expanded")?.0;
    let submit = rt.presented("create").ok_or("check")?.0;
    assert_eq!(
        submit,
        [expanded[0], expanded[1], collapsed[2], collapsed[3]]
    );
    assert!(expanded[0] < collapsed[0]);
    assert!((expanded[0] + expanded[2] - collapsed[0] - collapsed[2]).abs() < 1.);
    assert!(rt.find("create").ok_or("check")?.0 < rt.find("title").ok_or("field")?.0);
    for key in ["tab-1", "add-tab", "projects-home"] {
        rt.click(key);
        rt.frame(0.016);
        rt.frame(0.016);
        assert!(
            rt.elements()
                .iter()
                .any(|e| e.text.as_deref() == Some("Enter to create · Esc to cancel"))
        );
        assert_eq!(rt.state.name().text, "Poster");
        assert!(
            rt.elements()
                .iter()
                .any(|e| e.key.as_deref() == Some("title") && e.focused),
            "input lost focus after {key}"
        );
    }
    rt.key(KeyEvent {
        key: Key::Enter,
        mods: Default::default(),
    });
    rt.frame(0.016);
    assert_eq!(
        rt.state
            .library
            .projects
            .last()
            .ok_or("created")?
            .details
            .name,
        "Poster"
    );
    assert_eq!(rt.state.library.tabs.slots().len(), 2);
    assert_eq!(rt.state.library.tabs.active().project, Some(ProjectId(2)));
    Ok(())
}

#[test]
fn duplicate_tabs_use_their_own_camera_during_agent_edits_and_navigation()
-> Result<(), &'static str> {
    use hoop_core::tabs::Command;
    use hoop_design::board::{Gesture, Navigation};
    let mut rt = canvas(&Recorder::default())?;
    let id = ProjectId(1);
    let s = &mut rt.state;
    let size = (900., 720.);
    s.navigate(Gesture::Pan(80., 25.), size);
    let first = Camera::default().pan(80., 25.);
    let second = Camera::new(CanvasPoint { x: 100., y: 120. }, 2.).map_err(|_| "camera")?;
    let open = |s: &mut Desktop, cmd| s.agent_update(|lib, _| hoop_mcp::tab(lib, cmd));
    assert_eq!(open(s, Command::New(Some(id)))?.camera, first);
    s.agent_update(|lib, _| hoop_mcp::set_camera(lib, id, second));
    assert_eq!(open(s, Command::Select(TabId(1)))?.camera, first);
    assert_eq!(s.library.camera(&s.library.projects[0]), first);
    assert_eq!(open(s, Command::New(Some(id)))?.camera, second);
    open(s, Command::Select(TabId(1)))?;
    s.navigate(Gesture::Pan(30., 0.), size);
    assert_eq!(s.library.tabs.active().camera, first.pan(30., 0.));
    assert_eq!(open(s, Command::Select(TabId(2)))?.camera, second);
    Ok(())
}

mod viewport;
