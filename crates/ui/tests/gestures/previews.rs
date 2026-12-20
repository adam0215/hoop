use super::*;

#[test]
fn live_pan_and_zoom_reorder_missing_previews_without_a_rebuild() -> Result<(), &'static str> {
    use hoop_design::board::{Gesture, Navigation};
    let host = Recorder::default();
    let mut rt = canvas(&host)?;
    let order = || {
        host.requests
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
    assert_eq!(host.requests.borrow().len(), 2);
    rt.state.act(Action::Back);
    assert!(host.requests.borrow().is_empty());
    Ok(())
}

#[test]
fn provisional_pixels_stay_in_demand_until_validated() -> Result<(), &'static str> {
    let host = Recorder::default();
    let mut rt = canvas(&host)?;
    let request = host.requests.take()[0];
    let (w, h) = request.target;
    let image =
        || hoop_design::Preview::from_rgba(w, h, vec![0; (w * h * 4) as usize]).ok_or("image");
    let provisional = image()?;
    rt.update(|s, _| assert!(s.preview_provisional(request, provisional)));
    rt.frame(0.016);
    assert!(host.requests.take().contains(&request));

    let ready = image()?;
    rt.update(|s, _| assert!(s.preview_ready(request, Some(ready))));
    rt.frame(0.016);
    assert!(!host.requests.take().contains(&request));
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
    let requests = host.requests.take();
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
    assert!(host.requests.borrow().is_empty());
    // Zooming in should request the original resolution for the remaining frame.
    rt.update(|s, _| {
        s.agent_update(|library, _| {
            library.move_camera(project, Camera::default().pan(0., -1200.));
        });
    });
    rt.frame(0.016);
    assert!(
        matches!(host.requests.borrow().as_slice(), [request] if request.target == (4096,4096))
    );
    Ok(())
}
