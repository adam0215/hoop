use super::*;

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
        assert!(matches!(
            host.saved.borrow().last(),
            Some(Change::Comment(_))
        ));
    }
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
    assert!(host.saved.borrow().is_empty());
    Ok(())
}
