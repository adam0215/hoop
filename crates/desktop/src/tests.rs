mod accessibility;

use hoop_core::{
    Bounds, CanvasPoint,
    library::{Change, Edit},
};
use hoop_storage::local_project;
use std::{fs, thread};

use super::*;
use hoop_core::library::LOCAL_USER;
use hoop_core::{Camera, ScreenPoint};
use hoop_design::board::{Gesture, Navigation};
use hoop_ui::desktop::Route;
use rune::{Env, Key, KeyEvent, Runtime};

fn open(path: PathBuf, simulated: bool) -> Result<Desktop, Box<dyn std::error::Error>> {
    launch(move || Ok(path), simulated, false)()
}

fn runtime() -> Runtime<Desktop> {
    let mut rt = Runtime::new(
        sample(true),
        |s, cx| s.view(cx).into(),
        (900., 720.),
        Env::new(true, 1.),
    );
    let _ = rt.add_font(hoop_design::SERIF);
    rt.frame(0.);
    rt
}
#[test]
fn idle_focus_schedules_its_own_frames() -> Result<(), &'static str> {
    let mut rt = runtime();
    rt.poll = Some(poll_desktop);
    let id = ProjectId(1);
    rt.update(|s, _| {
        s.act(Action::Open(id));
        s.navigate(Gesture::Pan(8000., 0.), (900., 720.));
    });
    rt.frame(0.016);
    rt.settle_all();
    rt.frame(0.016);
    rt.update(|s, _| {
        s.focus_frame(
            FrameId {
                project: id,
                number: 0,
            },
            (900., 720.),
        )
    });
    rt.frame(0.016);
    assert!(rt.next_wake().is_some());
    for _ in 0..24 {
        rt.frame(0.016);
    }
    let camera = rt.state.library.entry(id).ok_or("entry")?.camera;
    assert_eq!(
        camera.to_screen(CanvasPoint { x: 220., y: 380. }),
        ScreenPoint { x: 450., y: 402. }
    );
    Ok(())
}

fn click(rt: &mut Runtime<Desktop>, key: &str) {
    assert!(
        rt.find(key).is_some(),
        "missing {key} on {:?}",
        rt.state.route()
    );
    rt.click(key);
    rt.settle_all();
    rt.frame(0.016);
}
fn type_in(rt: &mut Runtime<Desktop>, key: &str, value: &str) {
    click(rt, key);
    rt.key(KeyEvent {
        key: Key::Text(value.into()),
        mods: Default::default(),
    });
    rt.frame(0.016);
}
#[test]
fn writer_failure_warns_and_keeps_ownership_until_shutdown()
-> Result<(), Box<dyn std::error::Error>> {
    let path = env::temp_dir().join(format!(
        "hoop-failed-save-{}-{}.sqlite",
        std::process::id(),
        chrono_now()
    ));
    let mut desktop = open(path.clone(), false)?;
    desktop.agent_update(|_, host| {
        // A second registration violates the database's single-user key.
        host.save(Change::Register("Alma".into()));
        host.save(Change::Register("Duplicate".into()));
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while !desktop.poll() {
        assert!(
            std::time::Instant::now() < deadline,
            "missing writer failure"
        );
        thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(!desktop.poll());
    assert!(open(path.clone(), false).is_err());
    let mut rt = Runtime::new(
        desktop,
        |s, cx| s.view(cx).into(),
        (500., 500.),
        Env::new(false, 1.),
    );
    rt.frame(0.);
    assert!(rt.find("save-warning").is_some());
    rt.state.agent_update(|_, host| {
        assert!(host.save_failed());
        host.save(Change::Appearance(Appearance::Dark));
    });
    drop(rt);
    let reopened = open(path.clone(), false)?;
    assert_eq!(reopened.library.appearance(), Appearance::System);
    assert_eq!(reopened.library.users[&LOCAL_USER].name, "Alma");
    drop(reopened);
    fs::remove_file(path)?;
    Ok(())
}

#[test]
fn large_library_mounts_a_window_of_rows_and_opens_the_filtered_id() {
    let mut desktop = sample(false);
    for n in 6..=1000 {
        desktop.library.add(local_project(format!("Draft {n}")));
    }
    let mut rt = Runtime::new(
        desktop,
        |s, cx| s.view(cx).into(),
        (900., 720.),
        Env::new(false, 1.),
    );
    rt.frame(0.);
    assert!(rt.find("project-1000").is_some());
    assert!(rt.find("project-500").is_none());
    rt.wheel(450., 400., -2400.);
    rt.settle_all();
    rt.frame(0.016);
    assert!(rt.find("project-1000").is_none());
    type_in(&mut rt, "search", "Draft 500");
    click(&mut rt, "project-500");
    assert_eq!(rt.state.route(), Route::Canvas(ProjectId(500)));
}

fn wait_for_canvas(staged: &mut Desktop) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !staged.poll() {
        assert!(std::time::Instant::now() < deadline);
        thread::yield_now();
    }
}

#[test]
fn tab_switch_before_canvas_restore_keeps_the_latest_view() -> Result<(), Box<dyn std::error::Error>>
{
    use hoop_design::tabs::{Action as TabAction, Controls as TabControls};
    let path = env::temp_dir().join(format!("hoop-staged-tabs-{}.sqlite", std::process::id()));
    let mut desktop = open(path.clone(), false)?;
    desktop.name().text = "Alma".into();
    desktop.act(Action::Register);
    for name in ["Paper", "Ink"] {
        if name == "Ink" {
            desktop.tab_action(TabAction::Add);
        }
        desktop.act(Action::New);
        desktop.name().text = name.into();
        desktop.act(Action::Create);
    }
    let id = ProjectId(1);
    let edit = Edit::Create {
        name: "Cover".into(),
        bounds: Bounds::new(CanvasPoint { x: 25., y: 120. }, 100., 100.).map_err(|_| "bounds")?,
        content: "export default () => <div/>".into(),
    };
    desktop.agent_update(|lib, host| -> Result<(), &'static str> {
        host.save(lib.commit(id, vec![edit], "Cover", 1).ok_or("commit")?);
        Ok(())
    })?;
    drop(desktop);

    let file = path.clone();
    let mut staged = launch(move || Ok(file), false, true)()?;
    assert_eq!(staged.route(), Route::Canvas(ProjectId(2)));
    assert!(staged.library.entry(id).ok_or("index")?.metadata.is_empty());
    staged.tab_action(TabAction::Select(TabId(1)));
    staged.navigate(Gesture::Pan(30., 10.), (900., 720.));
    wait_for_canvas(&mut staged);
    assert_eq!(staged.route(), Route::Canvas(id));
    assert_eq!(staged.library.entry(id).ok_or("canvas")?.metadata.len(), 1);
    drop(staged);

    let file = path.clone();
    let mut restored = launch(move || Ok(file), false, true)()?;
    assert_eq!(restored.route(), Route::Canvas(id));
    assert_eq!(
        restored.library.entry(id).ok_or("camera")?.camera,
        Camera::default().pan(30., 10.)
    );
    restored.act(Action::Settings);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while restored
        .library
        .entry(id)
        .ok_or("canvas")?
        .metadata
        .is_empty()
    {
        restored.poll();
        assert!(std::time::Instant::now() < deadline);
        thread::yield_now();
    }
    assert_eq!(restored.route(), Route::Settings);
    restored.act(Action::Back);
    assert_eq!(restored.route(), Route::Canvas(id));
    drop(restored);
    fs::remove_file(path)?;
    Ok(())
}

#[test]
fn first_launch_survives_restart() -> Result<(), Box<dyn std::error::Error>> {
    let path = env::temp_dir().join(format!(
        "hoop-desktop-{}-{}.sqlite",
        std::process::id(),
        chrono_now()
    ));
    let mut rt = Runtime::new(
        open(path.clone(), false)?,
        |s, cx| s.view(cx).into(),
        (500., 500.),
        Env::new(false, 1.),
    );
    rt.frame(0.);
    assert_eq!(rt.state.route(), Route::Welcome);
    click(&mut rt, "continue");
    assert_eq!(rt.state.route(), Route::Welcome);
    type_in(&mut rt, "profile-name", "  Adam  ");
    click(&mut rt, "continue");
    assert_eq!(rt.state.route(), Route::Home);
    click(&mut rt, "start");
    type_in(&mut rt, "title", "Field notes");
    click(&mut rt, "create");
    let id = ProjectId(1);
    assert_eq!(rt.state.route(), Route::Canvas(id));
    rt.update(|s, _| {
        s.navigate(Gesture::Pan(120., -300.), (500., 500.));
    });
    click(&mut rt, "back");
    click(&mut rt, "settings");
    click(&mut rt, "dark");
    drop(rt);
    let reopened = open(path.clone(), false)?;
    assert_eq!(reopened.route(), Route::Home);
    assert_eq!(
        reopened
            .library
            .users
            .get(&LOCAL_USER)
            .map(|u| u.name.as_str()),
        Some("Adam")
    );
    assert_eq!(reopened.library.appearance(), Appearance::Dark);
    assert_eq!(
        reopened.library.entry(id).map(|p| p.camera),
        Some(Camera::default().pan(120., -300.))
    );
    drop(reopened);

    let file = path.clone();
    let mut staged = launch(move || Ok(file), false, true)()?;
    staged.act(Action::Open(id));
    assert_eq!(staged.route(), Route::Canvas(id));
    wait_for_canvas(&mut staged);
    assert_eq!(staged.route(), Route::Canvas(id));
    drop(staged);
    fs::remove_file(path)?;
    Ok(())
}

#[test]
fn same_project_tabs_restore_distinct_views_and_seed_the_next_tab()
-> Result<(), Box<dyn std::error::Error>> {
    use hoop_design::tabs::{Action as TabAction, Controls as TabControls};
    let path = env::temp_dir().join(format!("hoop-views-{}.sqlite", std::process::id()));
    let mut desktop = open(path.clone(), false)?;
    desktop.name().text = "Alma".into();
    desktop.act(Action::Register);
    desktop.act(Action::New);
    desktop.name().text = "Posters".into();
    desktop.act(Action::Create);
    let id = ProjectId(1);
    let size = (900., 720.);
    desktop.navigate(Gesture::Pan(90., -20.), size);
    let first = desktop.library.tabs.active().camera;
    desktop.tab_action(TabAction::Add);
    desktop.act(Action::Open(id));
    assert_eq!(desktop.library.tabs.active().camera, first);
    desktop.navigate(Gesture::Zoom(ScreenPoint { x: 120., y: 80. }, 2.), size);
    let second = desktop.library.tabs.active().camera;
    assert_ne!(first, second);
    drop(desktop);
    let mut restored = open(path.clone(), false)?;
    assert_eq!(restored.library.tabs.active().camera, second);
    restored.tab_action(TabAction::Select(TabId(1)));
    assert_eq!(restored.library.tabs.active().camera, first);
    restored.tab_action(TabAction::Add);
    restored.act(Action::Open(id));
    assert_eq!(restored.library.tabs.active().camera, second);
    drop(restored);
    fs::remove_file(path)?;
    Ok(())
}

#[test]
fn tabs_survive_restart_including_agent_reordering() -> Result<(), Box<dyn std::error::Error>> {
    use hoop_core::tabs::Command;
    use hoop_design::tabs::{Action as TabAction, Controls as TabControls};
    let path = env::temp_dir().join(format!(
        "hoop-tabs-{}-{}.sqlite",
        std::process::id(),
        chrono_now()
    ));
    let mut desktop = open(path.clone(), false)?;
    desktop.name().text = "Alma".into();
    desktop.act(Action::Register);
    for name in ["Paper", "Ink"] {
        desktop.act(Action::New);
        desktop.name().text = name.into();
        desktop.act(Action::Create);
        desktop.tab_action(TabAction::Add);
    }
    desktop.tab_action(TabAction::Add);
    desktop.tab_action(TabAction::Close(TabId(4)));
    desktop.tab_action(TabAction::Select(TabId(2)));
    desktop.navigate(Gesture::Pan(22., -18.), (900., 720.));
    desktop
        .agent_update(|lib, _| lib.apply_tab(Command::Order(&[TabId(3), TabId(2), TabId(1)])))?;
    let expected = desktop.library.tabs.slots().to_vec();
    drop(desktop);

    let mut restored = open(path.clone(), false)?;
    assert_eq!(restored.library.tabs.slots(), expected);
    assert_eq!(restored.library.tabs.active().id, TabId(2));
    assert_eq!(restored.route(), Route::Canvas(ProjectId(2)));
    assert!(restored.library.tabs.warm(ProjectId(2)));
    assert!(!restored.library.tabs.warm(ProjectId(1)));
    assert_eq!(
        restored.library.entry(ProjectId(2)).map(|e| e.camera),
        Some(Camera::default().pan(22., -18.))
    );
    restored.tab_action(TabAction::Add);
    assert_eq!(restored.library.tabs.active().id, TabId(5));
    drop(restored);
    let home = open(path.clone(), false)?;
    assert_eq!(home.route(), Route::Home);
    assert_eq!(home.library.tabs.active().id, TabId(5));
    drop(home);
    fs::remove_file(path)?;
    Ok(())
}

#[test]
fn search_sort_and_appearance() {
    let mut rt = runtime();
    type_in(&mut rt, "search", "THREAD-2");
    assert!(rt.find("project-2").is_some());
    assert!(rt.find("project-1").is_none());
    click(&mut rt, "clear");
    click(&mut rt, "sort");
    click(&mut rt, "name");
    let first = rt.find("project-5");
    let later = rt.find("project-1");
    assert!(
        matches!((first,later),(Some((_,a)),Some((_,b))) if a<b),
        "expected alphabetical order: {first:?}, {later:?}, {:?}",
        rt.state.route()
    );
    click(&mut rt, "settings");
    click(&mut rt, "light");
    assert_eq!(rt.state.library.appearance(), Appearance::Light);
    click(&mut rt, "dark");
    rt.set_system_dark(false);
    rt.frame(0.016);
    assert!(rt.state.library.appearance().dark(rt.env().system_dark));
    click(&mut rt, "system");
    assert!(!rt.state.library.appearance().dark(rt.env().system_dark));
    click(&mut rt, "back");
    assert_eq!(rt.state.route(), Route::Home);
}
#[test]
fn settings_return_to_the_active_project_and_panels_are_project_local() {
    let mut rt = runtime();
    click(&mut rt, "project-1");
    click(&mut rt, "comments");
    assert!(rt.find("settings").is_none());
    rt.update(|s, _| s.act(Action::Settings));
    rt.frame(0.016);
    click(&mut rt, "dark");
    click(&mut rt, "back");
    assert_eq!(rt.state.route(), Route::Canvas(ProjectId(1)));
    assert!(rt.find("comments-panel").is_some());
    click(&mut rt, "back");
    click(&mut rt, "project-2");
    assert!(rt.find("comments-panel").is_none());
    click(&mut rt, "back");
    click(&mut rt, "project-1");
    assert!(rt.find("comments-panel").is_some());
    assert_eq!(rt.state.library.appearance(), Appearance::Dark);
}

#[test]
fn history_and_comments_share_one_project_local_panel() {
    let mut rt = runtime();
    let panels = |rt: &Runtime<Desktop>| {
        (
            rt.find("comments-panel").is_some(),
            rt.find("history-panel").is_some(),
        )
    };
    click(&mut rt, "project-1");
    assert_eq!(panels(&rt), (false, false));
    click(&mut rt, "comments");
    click(&mut rt, "history");
    assert_eq!(panels(&rt), (false, true));
    click(&mut rt, "back");
    click(&mut rt, "project-2");
    assert_eq!(panels(&rt), (false, false));
    click(&mut rt, "back");
    click(&mut rt, "project-1");
    assert_eq!(panels(&rt), (false, true));
    click(&mut rt, "comments");
    assert_eq!(panels(&rt), (true, false));
    click(&mut rt, "history");
    for expected in [(true, false), (false, false)] {
        rt.update(|s, _| {
            assert!(s.shortcut("b", true));
        });
        rt.frame(0.016);
        assert_eq!(panels(&rt), expected);
    }
    click(&mut rt, "history");
    click(&mut rt, "close-history");
    assert_eq!(panels(&rt), (false, false));
}

#[test]
fn create_pan_and_reopen() {
    let mut rt = runtime();
    click(&mut rt, "new");
    type_in(&mut rt, "title", "Paper");
    click(&mut rt, "create");
    let id = ProjectId(6);
    assert_eq!(rt.state.route(), Route::Canvas(id));
    let camera = |rt: &Runtime<Desktop>| rt.state.library.entry(id).map(|e| e.camera);
    assert_eq!(camera(&rt), Some(Camera::default()));
    rt.pointer_down(120., 200.);
    rt.pointer_move(200., 240.);
    rt.pointer_up(200., 240.);
    rt.frame(0.016);
    assert_ne!(camera(&rt), Some(Camera::default()));
    let target = ScreenPoint { x: 100., y: 100. };
    let original = camera(&rt).map(|c| c.to_canvas(target));
    rt.update(|s, _| {
        s.navigate(Gesture::Zoom(target, 2.), (900., 720.));
    });
    assert_eq!(camera(&rt).map(|c| c.to_canvas(target)), original);
    rt.update(|s, _| {
        s.navigate(Gesture::Pan(200000., -300000.), (900., 720.));
    });
    rt.frame(0.016);
    let saved = camera(&rt);
    click(&mut rt, "back");
    click(&mut rt, "project-1");
    assert!(rt.find("back").is_some_and(|(x, _)| x < 80.));
    assert!(rt.find("comments").is_some_and(|(x, _)| x > 820.));
    click(&mut rt, "comments");
    assert!(rt.find("comments-panel").is_some());
    click(&mut rt, "close-comments");
    assert!(rt.find("comments-panel").is_none());
    click(&mut rt, "back");
    click(&mut rt, "project-6");
    assert_eq!(camera(&rt), saved);
}
