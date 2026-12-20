//! Exercise the real Rune pointer and keyboard paths with a recording local host.
use hoop_core::workspace::Activity;
use hoop_core::{
    Bounds, CanvasPoint, FrameId, FramePoint, ProjectId,
    library::{Change, Details, Edit, Entry, Library},
};
use hoop_design::chrome::{Action, Controls};
use hoop_ui::desktop::{Desktop, Host, PreviewRequest, Update};
use rune::{Env, Key, KeyEvent, Runtime};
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
            thread: None,
            created: 1,
            date: self.date(1),
        }
    }
}

const FRAME: FrameId = FrameId {
    project: ProjectId(1),
    number: 0,
};

fn canvas(host: &Recorder) -> Result<Runtime<Desktop>, &'static str> {
    let mut library = Library::default();
    library.register("Alma");
    library.add(host.local_details("Samples".into()));
    let mut edits = Vec::new();
    for x in [100., 480.] {
        edits.push(Edit::Create {
            name: "Checkout".into(),
            bounds: Bounds::new(CanvasPoint { x, y: 180. }, 320., 300.).map_err(|_| "bounds")?,
            content: String::new(),
        });
    }
    library
        .commit(FRAME.project, edits, "Alternatives", 1)
        .ok_or("commit")?;
    library
        .breakpoint(FRAME, Some(vec![96, 320, 420]), None)
        .ok_or("breakpoints")?;
    library
        .work(FRAME.project, Some(FRAME), 1)
        .ok_or("activity")?;
    let mut desktop = Desktop::new(library, Box::new(host.clone()));
    desktop.act(Action::Open(FRAME.project));
    host.0.take();
    let mut rt = Runtime::new(
        desktop,
        |s, cx| s.view(cx).into(),
        (900., 720.),
        Env::new(true, 1.),
    );
    rt.frame(0.);
    Ok(rt)
}

fn click(rt: &mut Runtime<Desktop>, key: &str) {
    assert!(rt.find(key).is_some(), "missing {key}");
    rt.click(key);
    rt.frame(0.016);
}

#[test]
fn narrower_breakpoint_requires_a_new_layout_even_for_equal_thumbnail_sizes()
-> Result<(), &'static str> {
    use hoop_design::Preview;
    let host = Recorder::default();
    let mut rt = canvas(&host)?;
    let wide = host
        .1
        .take()
        .into_iter()
        .find(|r| r.id == FRAME)
        .ok_or("wide")?;
    let image = || Preview::from_rgba(320, 300, vec![0; 320 * 300 * 4]);
    assert!(rt.state.preview_ready(wide, image()));
    click(&mut rt, "frame-1-0-breakpoints");
    host.1.take();
    click(&mut rt, "frame-1-0-width-96");
    let narrow = host
        .1
        .take()
        .into_iter()
        .find(|r| r.id == FRAME)
        .ok_or("narrow")?;
    assert_eq!(wide.iteration, narrow.iteration);
    assert_eq!(narrow.layout, (96, 300));
    assert!(!rt.state.preview_ready(wide, image()));
    assert!(
        rt.state
            .preview_ready(narrow, Preview::from_rgba(96, 300, vec![0; 96 * 300 * 4]))
    );
    // Apply the same library operation as the agent's select_breakpoint.
    let camera = hoop_core::Camera::new(CanvasPoint { x: 0., y: 0. }, 0.25).map_err(|_| "zoom")?;
    let scaled = |s: &Desktop| {
        PreviewRequest::for_camera(
            &s.library.entry(FRAME.project)?.project,
            FRAME,
            wide.iteration,
            2,
            camera,
        )
    };
    let before = scaled(&rt.state).ok_or("before")?;
    rt.update(|s, _| {
        s.agent_update(|lib, _| {
            assert!(
                lib.breakpoint(FRAME, Some(vec![95, 96]), Some(95))
                    .is_some()
            );
        })
    });
    let after = scaled(&rt.state).ok_or("after")?;
    assert_eq!(before.target, after.target);
    assert_ne!(before, after);
    assert!(
        !rt.state
            .preview_ready(before, Preview::from_rgba(48, 150, vec![0; 48 * 150 * 4]))
    );
    Ok(())
}

#[test]
fn breakpoint_menu_reflows_neighbors_and_remains_reachable_when_narrow() -> Result<(), &'static str>
{
    let host = Recorder::default();
    let mut rt = canvas(&host)?;
    assert!(rt.find("frame-1-0-working").is_some());
    assert!(rt.find("frame-1-1-working").is_none());
    let more = rt.find("frame-1-0-more").ok_or("actions")?;
    let widths = rt.find("frame-1-0-breakpoints").ok_or("breakpoints")?;
    let heart = rt.find("frame-1-0-favorite").ok_or("favorite")?;
    assert!(more.0 < widths.0 && widths.0 < heart.0);
    assert_eq!(more.1, widths.1);
    assert_eq!(widths.1, heart.1);
    assert!(rt.find("frame-1-1-breakpoints").is_none());
    assert!(rt.find("frame-1-0-width-320").is_none());
    click(&mut rt, "frame-1-0-breakpoints");
    assert!(rt.find("frame-1-0-info").is_none());
    assert!(rt.find("frame-1-0-width-420").is_some());
    click(&mut rt, "frame-1-0-width-320");
    assert!(rt.find("frame-breakpoints").is_none());
    assert!(host.0.borrow().is_empty());
    click(&mut rt, "frame-1-0-breakpoints");
    click(&mut rt, "frame-1-0-width-96");
    assert!(matches!(
        host.0.take().as_slice(),
        [Change::Layout(FRAME, _, _)]
    ));
    let entry = rt.state.library.entry(FRAME.project).ok_or("entry")?;
    assert_eq!(entry.project.selected(), None);
    assert_eq!(
        entry
            .project
            .frame(FRAME)
            .ok_or("frame")?
            .bounds
            .geometry()
            .1,
        96.
    );
    assert_eq!(entry.project.scene().0[1].bounds.geometry().0.x, 256.);
    rt.frame(1.);
    assert!(rt.find("frame-1-0-width-320").is_none());
    click(&mut rt, "frame-1-0-breakpoints");
    click(&mut rt, "frame-1-0-width-320");
    assert!(matches!(
        host.0.take().as_slice(),
        [Change::Layout(FRAME, _, _)]
    ));
    assert_eq!(
        rt.state
            .library
            .entry(FRAME.project)
            .ok_or("entry")?
            .project
            .frame(FRAME)
            .ok_or("frame")?
            .bounds
            .geometry()
            .1,
        320.
    );
    Ok(())
}

#[test]
fn frame_popovers_paint_above_comment_pins() -> Result<(), &'static str> {
    let mut rt = canvas(&Recorder::default())?;
    rt.update(|s, _| {
        s.library
            .comment(FRAME, FramePoint { x: 150., y: 100. }, None, "Note", 1);
    });
    rt.frame(0.016);
    let pin = rt.find("pin-1").ok_or("pin")?;
    for (button, panel) in [
        ("frame-1-0-more", "frame-menu"),
        ("frame-1-0-delete", "frame-confirm"),
    ] {
        click(&mut rt, button);
        let elements = rt.elements();
        let order = |key| elements.iter().position(|e| e.key.as_deref() == Some(key));
        assert!(order("pin-1").ok_or("pin")? < order(panel).ok_or("panel")?);
    }
    rt.key(KeyEvent {
        key: Key::Escape,
        mods: Default::default(),
    });
    rt.frame(0.016);
    assert_eq!(rt.find("pin-1"), Some(pin));
    Ok(())
}

#[test]
fn frame_menu_dismisses_and_only_confirmation_deletes() -> Result<(), &'static str> {
    let host = Recorder::default();
    let mut rt = canvas(&host)?;
    click(&mut rt, "frame-1-0-more");
    assert!(rt.find("frame-1-0-history").is_some());
    assert!(rt.find("frame-1-0-info").is_some());
    assert!(rt.find("frame-1-0-width-320").is_none());
    rt.key(KeyEvent {
        key: Key::Down,
        mods: Default::default(),
    });
    rt.frame(0.016);
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.key.as_deref() == Some("frame-1-0-history") && e.focused)
    );
    assert!(rt.find("frame-1-0-play").is_some());
    rt.key(KeyEvent {
        key: Key::Escape,
        mods: Default::default(),
    });
    rt.frame(0.016);
    assert!(rt.find("frame-menu").is_none());
    click(&mut rt, "frame-1-0-more");
    click(&mut rt, "frame-1-0-delete");
    assert!(rt.find("frame-1-0-cancel").is_none());
    assert!(rt.find("frame-1-0-confirm-delete").is_some());
    let elements = rt.elements();
    let dialog_text = elements
        .iter()
        .filter(|e| e.path.contains("/frame-confirm/"))
        .filter_map(|e| e.text.as_deref())
        .collect::<Vec<_>>();
    assert_eq!(dialog_text, ["Delete frame?", "Delete frame"]);
    // Repeating Enter after opening the prompt must not delete the frame.
    rt.key(KeyEvent {
        key: Key::Enter,
        mods: Default::default(),
    });
    rt.frame(0.016);
    assert!(rt.find("frame-confirm").is_some());
    rt.pointer_down(40., 630.);
    rt.pointer_up(40., 630.);
    rt.frame(0.016);
    assert!(rt.find("frame-confirm").is_none());
    click(&mut rt, "frame-1-0-more");
    click(&mut rt, "frame-1-0-delete");
    rt.key(KeyEvent {
        key: Key::Escape,
        mods: Default::default(),
    });
    rt.frame(0.016);
    assert!(rt.find("frame-confirm").is_none());
    assert!(host.0.borrow().is_empty());
    click(&mut rt, "frame-1-0-more");
    click(&mut rt, "frame-1-0-delete");
    click(&mut rt, "frame-1-0-confirm-delete");
    assert!(matches!(
        host.0.take().as_slice(),
        [Change::DeleteFrame(FRAME)]
    ));
    assert!(
        rt.state
            .library
            .entry(FRAME.project)
            .ok_or("entry")?
            .project
            .frame(FRAME)
            .is_none()
    );
    assert!(rt.find("frame-1-1").is_some());
    Ok(())
}

#[test]
fn hiding_controls_releases_tab_overflow_for_space_pan() -> Result<(), &'static str> {
    use hoop_core::tabs::Command;

    for agent in [false, true] {
        let mut rt = canvas(&Recorder::default())?;
        rt.update(|s, _| {
            for _ in 1..8 {
                s.agent_update(|lib, _| {
                    assert!(hoop_mcp::tab(lib, Command::New(Some(FRAME.project))).is_ok());
                });
            }
        });
        rt.frame(0.016);
        click(&mut rt, "tab-overflow");
        assert!(rt.find("hidden-tabs").is_some());
        assert!(!rt.state.shortcut(" ", true));

        rt.update(|s, _| {
            if agent {
                s.agent_update(|lib, _| assert!(lib.set_canvas_ui(FRAME.project, false).is_ok()));
            } else {
                assert!(s.toggle_canvas_ui());
            }
        });
        rt.frame(0.016);
        assert!(rt.find("tab-bar").is_none());
        assert!(rt.state.shortcut(" ", true));

        let start = rt.state.library.tabs.active().camera;
        rt.pointer_down(180., 250.);
        rt.pointer_move(220., 250.);
        rt.frame(0.016);
        assert_eq!(rt.state.library.tabs.active().camera, start.pan(40., 0.));
        rt.pointer_up(220., 250.);
        rt.update(|s, _| {
            assert!(s.shortcut(" ", false));
            assert!(s.toggle_canvas_ui());
        });
        rt.frame(0.016);
        assert!(rt.find("tab-bar").is_some());
        assert!(rt.find("hidden-tabs").is_none());
    }
    Ok(())
}

#[test]
fn hiding_controls_dismisses_the_menu_but_keeps_the_artwork() -> Result<(), &'static str> {
    let mut rt = canvas(&Recorder::default())?;
    click(&mut rt, "frame-1-0-more");
    for hidden in [true, false] {
        rt.update(|s, _| {
            s.agent_update(|library, _| {
                assert!(library.set_canvas_ui(FRAME.project, !hidden).is_ok());
            })
        });
        rt.frame(0.016);
        assert_eq!(rt.find("frame-1-0-title").is_none(), hidden);
        assert_eq!(rt.find("frame-1-0-working").is_none(), hidden);
        assert_eq!(rt.find("frame-1-0-more").is_none(), hidden);
        assert!(rt.find("frame-menu").is_none());
        assert!(rt.find("frame-1-0").is_some());
    }
    Ok(())
}

#[test]
fn live_controls_match_agent_state_and_close_stale_sessions() -> Result<(), &'static str> {
    let host = Recorder::default();
    let mut rt = canvas(&host)?;
    click(&mut rt, "follow-agent");
    assert!(rt.state.library.projects[0].activity().follow);
    rt.update(|s, _| {
        s.tick_activity();
    });
    assert_eq!(rt.state.library.projects[0].activity().focus, None);
    rt.settle_all();
    click(&mut rt, "frame-1-0-more");
    click(&mut rt, "frame-1-0-play");
    assert_eq!(rt.state.playing(), Some(FRAME));
    assert_eq!(rt.state.library.projects[0].activity().playing, Some(FRAME));
    assert!(rt.find("web-1-0").is_some());
    rt.update(|s, _| {
        assert!(s.toggle_canvas_ui());
    });
    rt.frame(0.016);
    assert!(rt.find("stop-preview").is_none());
    assert!(rt.find("web-1-0").is_some());
    rt.update(|s, _| {
        s.agent_update(|lib, _| {
            assert!(lib.set_playing_frame(FRAME.project, None).is_ok());
            let expired = host.now() - Activity::TIMEOUT_SECONDS;
            assert!(lib.work(FRAME.project, Some(FRAME), expired).is_some());
            assert!(lib.set_canvas_ui(FRAME.project, true).is_ok());
        });
        assert_eq!(s.tick_activity(), (true, None));
        assert!(!s.web_ready(0, Err(())));
    });
    rt.frame(0.016);
    assert!(rt.find("web-1-0").is_none());
    assert!(rt.find("frame-1-0-working").is_none());
    assert!(rt.find("follow-agent").is_some());
    Ok(())
}

#[test]
fn hidden_artwork_never_starts_a_draft_and_native_comments_end_web_input()
-> Result<(), &'static str> {
    let mut rt = canvas(&Recorder::default())?;
    rt.update(|s, _| {
        assert!(s.toggle_canvas_ui());
    });
    rt.frame(0.016);
    rt.pointer_down(180., 250.);
    rt.pointer_up(180., 250.);
    rt.frame(0.016);
    rt.update(|s, _| {
        assert!(s.toggle_canvas_ui());
        s.toggle_play(FRAME);
    });
    rt.frame(0.016);
    assert!(!rt.state.web_focused());
    rt.pointer_down(180., 250.);
    rt.pointer_up(180., 250.);
    rt.frame(0.016);
    assert!(rt.state.web_focused());
    rt.pointer_down(580., 250.);
    rt.pointer_up(580., 250.);
    rt.frame(0.016);
    assert!(!rt.state.web_focused());
    assert_eq!(rt.state.playing(), None);
    assert!(!rt.state.toggle_canvas_ui());
    rt.update(|s, _| {
        s.agent_update(|lib, _| assert!(lib.set_canvas_ui(FRAME.project, false).is_err()));
    });
    let other = FrameId { number: 1, ..FRAME };
    rt.update(|s, _| s.agent_update(|lib, _| assert!(lib.delete_frame(other).is_none())));
    rt.frame(0.016);
    assert!(rt.find("comment-input").is_some());
    rt.key(KeyEvent {
        key: Key::Escape,
        mods: Default::default(),
    });
    rt.frame(0.016);
    rt.update(|s, _| s.agent_update(|lib, _| assert!(lib.delete_frame(other).is_some())));
    Ok(())
}

#[test]
fn removing_breakpoints_remotely_dismisses_their_open_menu() -> Result<(), &'static str> {
    let mut rt = canvas(&Recorder::default())?;
    click(&mut rt, "frame-1-0-breakpoints");
    rt.update(|s, _| {
        s.agent_update(|lib, _| {
            assert!(lib.breakpoint(FRAME, Some(vec![]), None).is_some());
        })
    });
    rt.frame(0.016);
    assert!(rt.find("frame-breakpoints").is_none());
    assert!(rt.find("frame-1-0-breakpoints").is_none());
    click(&mut rt, "frame-1-0-more");
    assert!(rt.find("frame-1-0-info").is_some());
    Ok(())
}
