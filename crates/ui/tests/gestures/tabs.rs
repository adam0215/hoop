use super::*;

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
    assert!(matches!(host.saved.take().as_slice(),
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
    host.requests.take();
    let (x, y) = rt.find("tab-1").ok_or("first tab")?;
    rt.pointer_move(x, y);
    rt.frame(0.04);
    assert_eq!(host.requests.borrow().len(), 2);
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
