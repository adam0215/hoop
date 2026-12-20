use hoop_core::{Camera, CanvasPoint, Error, Project, ProjectId};
use hoop_design::Preview;
use hoop_mcp::{Tool, dispatch};
use hoop_ui::Review;
use rune::{Env, Runtime};

#[test]
fn headless_review_shares_selection_and_moves_with_tools() -> Result<(), Error> {
    for dark in [false, true] {
        let mut project = Project::new(ProjectId(7));
        let create = |x| Tool::CreateFrame {
            name: None,
            x,
            y: 10.,
            width: 100.,
            height: 120.,
        };
        let first = dispatch(&mut project, create(10.))?;
        let second = dispatch(&mut project, create(320.))?;
        for i in 1..9999 {
            dispatch(&mut project, create(320. + i as f64 * 120.))?;
        }
        assert_eq!(project.frame_name(second), Some("Variant 2"));
        let camera = Camera::new(CanvasPoint { x: 0., y: 0. }, 1.)?;
        let mut review = Review::new(project, camera, dark);
        let preview = Preview::from_rgba(2, 2, vec![255; 16]).ok_or(Error::InvalidGeometry)?;
        assert!(review.cache_preview(first, preview));
        let mut rt = Runtime::new(
            review,
            |s, cx| s.view(cx).into(),
            (320., 200.),
            Env::new(dark, 1.),
        );
        rt.frame(0.);
        assert!(rt.find("frame-7-0").is_some());
        assert!(rt.find("frame-7-1").is_none());
        assert!(rt.elements().len() < 10);
        rt.click("frame-7-0");
        rt.frame(0.016);
        assert_eq!(rt.state.project().selected(), Some(first));
        assert_eq!(rt.state.last_error(), None);
        rt.pointer_down(220., 170.);
        rt.pointer_up(220., 170.);
        rt.frame(0.016);
        assert_eq!(rt.state.project().selected(), None);
        rt.update(|s, _| {
            assert_eq!(
                dispatch(s.project_mut(), Tool::SelectFrame { id: second }),
                Ok(second)
            );
            let mut saved=None;
            assert_eq!(
                hoop_mcp::dispatch_with_save(
                    s.project_mut(),
                    Tool::MoveFrame {
                        id: first,
                        x: -200.,
                        y: 0.
                    },
                    |change| saved=Some(change),
                ),
                Ok(first)
            );
            assert!(matches!(saved, Some(hoop_core::library::Change::Move(id,point)) if id==first && point.x == -200.));
        });
        rt.frame(0.016);
        assert!(rt.find("frame-7-0").is_none());
        let next = Camera::new(CanvasPoint { x: 320., y: 0. }, 2.)?;
        rt.update(|s, _| s.set_camera(next));
        rt.frame(0.016);
        assert!(rt.find("frame-7-1").is_some());
        assert_eq!(rt.state.project().selected(), Some(second));
        rt.update(|s, _| hoop_mcp::clear_selection(s.project_mut()));
        assert_eq!(rt.state.project().selected(), None);
    }
    Ok(())
}

#[test]
fn first_run_uses_the_same_profile_rules_for_ui_and_mcp() {
    use hoop_core::library::{LOCAL_USER, Library};
    for register in [Library::register, hoop_mcp::register_user] {
        let mut library = Library::default();
        assert!(register(&mut library, "  ").is_none());
        assert!(register(&mut library, "\0").is_none());
        assert!(register(&mut library, "Alice\0Doe").is_none());
        assert!(register(&mut library, "  åsa   lind blom ").is_some());
        assert!(register(&mut library, "Other").is_none());
        assert_eq!(
            library.users.get(&LOCAL_USER).map(|u| u.initials.as_str()),
            Some("ÅL")
        );
        assert_eq!(
            hoop_core::library::User::new("Adam").map(|u| u.initials),
            Some("A".into())
        );
    }
}

#[test]
fn agent_creation_keeps_names_and_numbers_in_sync() -> Result<(), Error> {
    use hoop_core::library::Change;
    let mut project = Project::new(ProjectId(9));
    for (name, expected) in [
        (Some("  Editorial grid  "), "Editorial grid"),
        (Some("  "), "Variant 2"),
        (None, "Variant 3"),
    ] {
        let mut saved = None;
        let id = hoop_mcp::dispatch_with_save(
            &mut project,
            Tool::CreateFrame {
                name,
                x: 0.,
                y: 0.,
                width: 100.,
                height: 120.,
            },
            |change| saved = Some(change),
        )?;
        assert_eq!(project.frame_name(id), Some(expected));
        assert!(
            matches!(saved, Some(Change::FrameCreated(frame, label)) if frame.id==id && label==expected)
        );
    }
    Ok(())
}
