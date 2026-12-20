use super::*;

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
            assert!(matches!(host.saved.borrow().last(),Some(Change::Move(frame,p)) if *frame==id && p.x==x && p.y==y));
        }
    });
    let entry = rt.state.library.entry(id.project).ok_or("missing")?;
    assert_eq!(entry.meta(id).ok_or("metadata")?.iteration, Iteration(1));
    assert_eq!(
        entry.project.frame(id).ok_or("frame")?.bounds.geometry().0,
        CanvasPoint { x: 93., y: 147. }
    );
    assert_eq!(host.saved.borrow().len(), 4);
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
