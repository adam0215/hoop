//! Drive the history rail through Rune, including the pixels painted on the canvas.
use hoop_core::{
    Bounds, CanvasPoint, FrameId, FramePoint, Iteration, ProjectId,
    library::{Change, Details, Edit, Entry, Library},
};
use hoop_design::{
    Preview,
    chrome::{Action, Controls},
};
use hoop_ui::desktop::{Desktop, Host, PreviewRequest, Update};
use rune::{Env, Runtime};
use std::{cell::RefCell, rc::Rc};

const FRAME: FrameId = FrameId {
    project: ProjectId(1),
    number: 0,
};

#[derive(Default, Clone)]
struct Recorder {
    requests: Rc<RefCell<Vec<PreviewRequest>>>,
    saved: Rc<RefCell<Vec<Change>>>,
}

impl Host for Recorder {
    fn start(&mut self, _: rune::Waker) {}
    fn poll(&mut self) -> Option<Update> {
        None
    }
    fn request(&self, _: &Entry, request: PreviewRequest) {
        self.requests.borrow_mut().push(request);
    }
    fn now(&self) -> i64 {
        10
    }
    fn date(&self, _: i64) -> String {
        "Today".into()
    }
    fn time(&self, _: i64) -> String {
        "15:00".into()
    }
    fn save(&mut self, change: Change) {
        self.saved.borrow_mut().push(change);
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

fn deliver(rt: &mut Runtime<Desktop>, request: PreviewRequest, rgb: [u8; 3]) {
    let (w, h) = request.target;
    let [r, g, b] = rgb;
    let image = Preview::from_rgba(w, h, [r, g, b, 255].repeat((w * h) as usize));
    rt.update(|s, _| {
        s.preview_ready(request, image);
    });
}

fn canvas(host: &Recorder) -> Result<Runtime<Desktop>, &'static str> {
    let mut library = Library::default();
    library.register("Alma");
    library.add(host.local_details("Samples".into()));
    let mut edits = Vec::new();
    for (name, x) in [("Cover", 80.), ("Inside", 300.)] {
        let bounds = Bounds::new(CanvasPoint { x, y: 150. }, 160., 120.).map_err(|_| "bounds")?;
        edits.push(Edit::Create {
            name: name.into(),
            bounds,
            content: "Original".into(),
        });
    }
    library
        .commit(FRAME.project, edits, "First pass", 1)
        .ok_or("commit")?;
    library
        .comment(
            FRAME,
            FramePoint { x: 10., y: 10. },
            None,
            "More contrast",
            2,
        )
        .ok_or("comment")?;
    for (time, text) in [(3, "More contrast"), (4, "New title")] {
        library
            .commit(
                FRAME.project,
                vec![Edit::Update {
                    id: FRAME,
                    name: None,
                    bounds: None,
                    content: Some(text.into()),
                }],
                text,
                time,
            )
            .ok_or("revision")?;
    }
    let mut desktop = Desktop::new(library, Box::new(host.clone()));
    desktop.act(Action::Open(FRAME.project));
    host.saved.take();
    let mut rt = Runtime::new(
        desktop,
        |s, cx| s.view(cx).into(),
        (960., 740.),
        Env::new(true, 1.),
    );
    rt.frame(0.);
    let requests = host.requests.take();
    assert_eq!(requests.len(), 2);
    for request in requests {
        deliver(&mut rt, request, [0, 0, 255]);
    }
    rt.frame(0.016);
    Ok(rt)
}

fn hover(rt: &mut Runtime<Desktop>, key: &str) -> Result<(), &'static str> {
    let (x, y) = rt.find(key).ok_or("missing hover target")?;
    rt.pointer_move(x, y);
    rt.frame(0.016);
    Ok(())
}

fn pixel(rt: &mut Runtime<Desktop>, key: &str) -> Result<[u8; 3], String> {
    let (w, h, bytes) = rt
        .capture_subtree_pixels(key)?
        .to_rgba()
        .ok_or("no pixels")?;
    let i = ((h / 2 * w + w / 2) * 4) as usize;
    Ok([bytes[i], bytes[i + 1], bytes[i + 2]])
}

#[test]
fn lower_resolution_pixels_stay_visible_during_an_upgrade() -> Result<(), String> {
    let host = Recorder::default();
    let mut rt = canvas(&host)?;
    let small = PreviewRequest {
        id: FRAME,
        iteration: Iteration(3),
        layout: (160, 120),
        target: (80, 60),
    };
    deliver(&mut rt, small, [255, 0, 0]);
    rt.frame(0.032);
    assert_eq!(pixel(&mut rt, "frame-1-0")?, [255, 0, 0]);
    assert_eq!(
        host.requests.take(),
        [PreviewRequest {
            target: (160, 120),
            ..small
        }]
    );
    let full = PreviewRequest {
        target: (160, 120),
        ..small
    };
    let sharp = Preview::from_rgba(160, 120, [0, 255, 0, 255].repeat(160 * 120)).ok_or("pixels")?;
    rt.update(|s, _| assert!(s.preview_provisional(full, sharp.clone())));
    rt.frame(0.048);
    assert_eq!(pixel(&mut rt, "frame-1-0")?, [0, 255, 0]);
    assert!(host.requests.take().contains(&full));
    assert!(rt.state.confirm_preview(full, &sharp));
    assert!(!rt.state.confirm_preview(full, &sharp));
    Ok(())
}

#[test]
fn failed_refresh_keeps_the_installed_image_without_a_retry_loop() -> Result<(), String> {
    let host = Recorder::default();
    let mut rt = canvas(&host)?;
    let small = PreviewRequest {
        id: FRAME,
        iteration: Iteration(3),
        layout: (160, 120),
        target: (80, 60),
    };
    deliver(&mut rt, small, [0, 0, 255]);
    let full = PreviewRequest {
        target: (160, 120),
        ..small
    };
    let image = Preview::from_rgba(160, 120, [0, 255, 0, 255].repeat(160 * 120)).ok_or("pixels")?;
    rt.update(|s, _| {
        assert!(s.preview_provisional(full, image));
        assert!(!s.preview_ready(full, None));
    });
    rt.frame(0.032);
    assert_eq!(pixel(&mut rt, "frame-1-0")?, [0, 255, 0]);
    assert!(!host.requests.take().contains(&full));
    Ok(())
}

#[test]
fn hover_swaps_only_one_frame_and_leave_restores_cached_current() -> Result<(), String> {
    let host = Recorder::default();
    let mut rt = canvas(&host)?;
    rt.click("frame-1-0-title");
    rt.click("history");
    rt.settle_all();
    assert!(rt.find("revision-1-1").is_none());
    assert!(rt.find("version-revert-0-3").is_none());
    assert!(rt.find("version-duplicate-0-3").is_some());
    for name in ["Revert to v2 · Cover", "Duplicate v2 · Cover"] {
        assert!(
            rt.elements()
                .iter()
                .any(|e| e.focusable && e.role == "button" && e.label.as_deref() == Some(name))
        );
    }
    let requests = host.requests.take();
    assert!(
        requests
            .iter()
            .all(|r| r.id == FRAME && r.iteration < Iteration(3))
    );
    let old = |n| {
        requests
            .iter()
            .find(|r| r.iteration == Iteration(n))
            .copied()
            .ok_or("missing preload")
    };
    deliver(&mut rt, old(2)?, [0, 255, 0]);
    rt.frame(0.016);
    hover(&mut rt, "revision-2-0")?;
    assert_eq!(pixel(&mut rt, "frame-1-0")?, [0, 255, 0]);
    // A late neighbor must not replace the hovered image or the current one.
    deliver(&mut rt, old(1)?, [255, 0, 0]);
    rt.frame(0.016);
    host.requests.take();
    hover(&mut rt, "version-revert-0-2")?;
    assert_eq!(pixel(&mut rt, "frame-1-0")?, [0, 255, 0]);
    hover(&mut rt, "revision-1-0")?;
    assert_eq!(pixel(&mut rt, "frame-1-0")?, [255, 0, 0]);
    assert_eq!(pixel(&mut rt, "frame-1-1")?, [0, 0, 255]);
    rt.pointer_move(30., 600.);
    rt.frame(0.016);
    assert_eq!(pixel(&mut rt, "frame-1-0")?, [0, 0, 255]);
    assert!(host.requests.borrow().is_empty());
    assert!(host.saved.borrow().is_empty());
    hover(&mut rt, "revision-1-0")?;
    rt.update(|s, _| s.act(Action::Comments));
    rt.frame(0.016);
    assert_eq!(pixel(&mut rt, "frame-1-0")?, [0, 0, 255]);
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("v1"))
    );
    Ok(())
}

#[test]
fn legacy_rows_are_unavailable_and_actions_save_the_chosen_snapshot() -> Result<(), String> {
    let host = Recorder::default();
    let mut rt = canvas(&host)?;
    rt.update(|s, _| s.library.projects[0].log[0].snapshot = None);
    rt.click("history");
    rt.settle_all();
    assert!(rt.find("revision-1-1").is_some());
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("Unavailable"))
    );
    assert!(rt.find("version-revert-0-1").is_none());
    assert!(rt.find("version-duplicate-0-1").is_none());
    assert!(
        host.requests
            .borrow()
            .iter()
            .all(|r| r.iteration == Iteration(2))
    );
    rt.click("version-revert-0-2");
    let entry = &rt.state.library.projects[0];
    assert_eq!(
        entry
            .version(FRAME, Iteration(4))
            .ok_or("revert")?
            .meta
            .content
            .as_ref(),
        "More contrast"
    );
    assert_eq!(entry.project.selected(), None);
    rt.settle_all();
    rt.click("version-duplicate-0-3");
    let entry = &rt.state.library.projects[0];
    let copy = entry.project.selected().ok_or("copy")?;
    assert_eq!(copy.number, 2);
    assert_eq!(
        entry
            .version(copy, Iteration(1))
            .ok_or("duplicate")?
            .meta
            .content
            .as_ref(),
        "New title"
    );
    assert!(matches!(
        host.saved.borrow().as_slice(),
        [Change::Commit(_), Change::Commit(_)]
    ));
    Ok(())
}

#[test]
fn preload_is_bounded_and_follows_the_hovered_iteration() -> Result<(), String> {
    use hoop_design::board::SidebarControls;
    let host = Recorder::default();
    let mut rt = canvas(&host)?;
    let origin = CanvasPoint { x: 80., y: 150. };
    let large = Bounds::new(origin, 4096., 2048.).map_err(|_| "bounds")?;
    let normal = Bounds::new(origin, 160., 120.).map_err(|_| "bounds")?;
    for iteration in 4..=12 {
        let bounds = if iteration == 5 { large } else { normal };
        rt.state
            .library
            .commit(
                FRAME.project,
                vec![Edit::Update {
                    id: FRAME,
                    name: None,
                    bounds: Some(bounds),
                    content: None,
                }],
                "Resize",
                iteration,
            )
            .ok_or("commit")?;
    }
    let current = PreviewRequest::new(&rt.state.library.projects[0], FRAME, 2).ok_or("current")?;
    deliver(&mut rt, current, [0, 0, 255]);
    rt.update(|s, _| s.toggle_history());
    rt.frame(0.016);
    let iterations =
        |requests: &[PreviewRequest]| requests.iter().map(|r| r.iteration).collect::<Vec<_>>();
    assert_eq!(
        iterations(&host.requests.take()),
        [11, 10, 9, 8].map(Iteration)
    );
    rt.update(|s, _| s.hover_version(FRAME, Iteration(5), true));
    rt.frame(0.016);
    let requests = host.requests.take();
    assert_eq!(iterations(&requests), [5, 4, 6, 3].map(Iteration));
    assert_eq!(requests[0].target, (1024, 512));
    rt.update(|s, _| s.hover_version(FRAME, Iteration(5), false));
    rt.frame(0.016);
    deliver(&mut rt, requests[0], [255, 0, 0]);
    rt.frame(0.016);
    assert_eq!(pixel(&mut rt, "frame-1-0")?, [0, 0, 255]);
    Ok(())
}

#[test]
fn explicit_review_destinations_and_ui_buttons_share_the_same_panel() -> Result<(), &'static str> {
    use hoop_core::library::{Destination, ReviewPanel};
    let mut rt = canvas(&Recorder::default())?;
    for (panel, key) in [
        (ReviewPanel::Comments, "comments"),
        (ReviewPanel::History, "history"),
    ] {
        let target = Destination::Review(FRAME.project, Some(panel));
        rt.click(key);
        rt.frame(0.016);
        let view = format!("{key}-panel");
        assert!(rt.find(&view).is_some());
        rt.update(|desktop, _| {
            assert_eq!(desktop.show_destination(target), Ok(()));
        });
        rt.frame(0.016);
        assert!(rt.find(&view).is_some());
        rt.update(|desktop, _| {
            assert_eq!(
                desktop.show_destination(Destination::Review(FRAME.project, None)),
                Ok(())
            );
        });
        rt.frame(0.016);
        assert!(rt.find(&view).is_none());
    }
    Ok(())
}
