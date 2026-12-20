//! Native composition root. The optional demo never reads or writes real projects.
use hoop_core::library::{Appearance, Change, Details, Edit, Library, Provider};
use hoop_core::{Bounds, CanvasPoint, FrameId, ProjectId, ThreadId};
use hoop_design::chrome::{Action, Controls};
use hoop_storage::{Store, date, local_project};
use hoop_ui::desktop::{Arrow, Desktop, Host};
use rune::AppSpec;
use std::{
    env, fs,
    path::PathBuf,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering},
        mpsc::{Sender, channel},
    },
    thread,
};

mod bridge;
mod threads;

#[derive(Default)]
struct SaveStatus {
    failed: AtomicBool,
    wake: OnceLock<rune::Waker>,
}

impl SaveStatus {
    fn fail(&self) {
        self.failed.store(true, Ordering::Release);
        if let Some(wake) = self.wake.get() {
            wake();
        }
    }
}

struct Local {
    status: Arc<SaveStatus>,
    bridge: Option<bridge::Bridge>,
    simulated: bool,
    updates: Option<Sender<Change>>,
    writer: Option<thread::JoinHandle<()>>,
}
impl Host for Local {
    fn start(&mut self, wake: rune::Waker) {
        let _ = self.status.wake.set(wake.clone());
        self.bridge = Some(bridge::Bridge::start(
            wake,
            self.updates.is_some(),
            self.simulated,
        ));
    }
    fn poll(&mut self) -> Option<hoop_ui::desktop::Update> {
        self.bridge.as_mut()?.poll()
    }
    fn request(
        &self,
        entry: &hoop_core::library::Entry,
        request: hoop_ui::desktop::PreviewRequest,
    ) {
        if let Some(b) = &self.bridge {
            b.request(entry, request);
        }
    }
    fn integrated(&self) -> bool {
        self.bridge.as_ref().is_some_and(|b| b.threads.is_some())
    }
    fn thread_request(&self, request: hoop_ui::desktop::threads::Request) -> bool {
        self.bridge
            .as_ref()
            .and_then(|b| b.threads.as_ref())
            .is_some_and(|w| w.request(request))
    }
    fn now(&self) -> i64 {
        chrono_now()
    }
    fn date(&self, unix: i64) -> String {
        date(unix)
    }
    fn time(&self, unix: i64) -> String {
        hoop_storage::time(unix)
    }
    fn save_failed(&self) -> bool {
        self.status.failed.load(Ordering::Acquire)
    }
    fn save(&mut self, change: Change) {
        if !self.save_failed()
            && let Some(tx) = &self.updates
            && tx.send(change).is_err()
        {
            self.status.fail();
            eprintln!("Hoop: database writer stopped");
        }
    }
    fn local_details(&self, name: String) -> Details {
        local_project(name)
    }
}
impl Drop for Local {
    fn drop(&mut self) {
        drop(self.updates.take());
        if let Some(worker) = self.writer.take()
            && worker.join().is_err()
        {
            eprintln!("Hoop: could not flush changes");
        }
    }
}

fn database() -> std::io::Result<PathBuf> {
    if let Some(path) = env::var_os("HOOP_DB") {
        return Ok(path.into());
    }
    let base = if cfg!(target_os = "windows") {
        env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        env::var_os("HOME").map(|v| PathBuf::from(v).join("Library/Application Support"))
    } else {
        env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| env::var_os("HOME").map(|v| PathBuf::from(v).join(".local/share")))
    };
    let dir = base
        .ok_or(std::io::Error::other("Missing data directory"))?
        .join("Hoop");
    fs::create_dir_all(&dir)?;
    Ok(dir.join("hoop.sqlite"))
}

fn open(path: PathBuf, simulated: bool) -> Result<Desktop, Box<dyn std::error::Error>> {
    let (tx, rx) = channel();
    let (ready, start) = channel();
    let status = Arc::new(SaveStatus::default());
    let worker_status = status.clone();
    let writer = thread::spawn(move || {
        let loaded = (|| -> Result<_, String> {
            let store = Store::open(path).map_err(|e| e.to_string())?;
            let library = store.load().map_err(|e| e.to_string())?;
            Ok((store, library))
        })();
        match loaded {
            Err(e) => {
                let _ = ready.send(Err(e));
            }
            Ok((store, library)) => {
                if ready.send(Ok(library)).is_ok()
                    && let Err(e) = store.writer(&rx)
                {
                    worker_status.fail();
                    eprintln!("Hoop: save failed: {e}");
                    // Keep the database locked until Local drops its sender.
                    // Later edits may depend on the failed change, so never replay them.
                    rx.iter().for_each(drop);
                }
            }
        }
    });
    let library = start.recv()??;
    Ok(Desktop::new(
        library,
        Box::new(Local {
            bridge: None,
            status,
            simulated,
            updates: Some(tx),
            writer: Some(writer),
        }),
    ))
}

fn demo() -> Desktop {
    let mut library = Library::default();
    library.register("Alma Lind");
    for (n, title) in [
        "Forma — Identity system",
        "Studio journal",
        "Mobile checkout",
        "The archive",
        "A quiet place",
    ]
    .into_iter()
    .enumerate()
    {
        let created = chrono_now() - (n as i64 * 9 + 1) * 86400;
        library.add(
            Details {
                name: title.into(),
                created,
                date: date(created),
                provider: if n % 2 == 0 {
                    Provider::Codex
                } else {
                    Provider::Claude
                },
                external_thread: format!("thread-{}", n + 1),
            },
            ThreadId(n as u64 + 1),
        );
    }
    let id = ProjectId(1);
    let edits = ["Radial study", "Waveform", "Soft geometry"]
        .iter()
        .enumerate()
        .filter_map(|(i, name)| {
            let bounds = Bounds::new(
                CanvasPoint {
                    x: 80. + 320. * i as f64,
                    y: 180.,
                },
                280.,
                400.,
            )
            .ok()?;
            Some(Edit::Create {
                name: (*name).into(),
                bounds,
                content: include_str!("forma.ts").replace("INDEX", &i.to_string()),
            })
        })
        .collect();
    library.commit(
        id,
        edits,
        "Explore three cover directions",
        chrono_now() - 86000,
    );
    for (number, body) in [
        "Love this direction.",
        "Try a little more space above the title.",
        "Can we bring the smaller type from the first version into this one?",
    ]
    .into_iter()
    .enumerate()
    {
        library.comment(
            FrameId {
                project: id,
                number: number as u64,
            },
            CanvasPoint { x: 32., y: 100. },
            None,
            body,
            chrono_now() - 3600 * (3 - number as i64),
        );
    }
    let mut desktop = Desktop::new(
        library,
        Box::new(Local {
            bridge: None,
            status: Default::default(),
            simulated: false,
            updates: None,
            writer: None,
        }),
    );
    bridge::preload(&mut desktop);
    desktop
}
fn chrono_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

fn arrow_key(event: &rune::KeyEvent) -> Option<Arrow> {
    let mods = event.mods;
    if mods.cmd || mods.ctrl || mods.alt || mods.logo {
        return None;
    }
    if let rune::Key::Left = event.key {
        Some(Arrow::Left)
    } else if let rune::Key::Right = event.key {
        Some(Arrow::Right)
    } else if let rune::Key::Up = event.key {
        Some(Arrow::Up)
    } else if let rune::Key::Down = event.key {
        Some(Arrow::Down)
    } else {
        None
    }
}

fn poll_desktop(s: &mut Desktop, now: f64, tx: &mut rune::Tx) -> bool {
    let changed = s.poll();
    let expired = s.expire_guides(now);
    let flight = s.tick_gestures(now);
    if flight {
        // The camera is already interpolated. The first sample has zero
        // displacement, so even an idle canvas needs an explicit next frame.
        tx.wake_after(std::time::Duration::ZERO);
    }
    if flight || expired {
        tx.instant();
    }
    changed || flight || expired
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let demo_mode = env::args().any(|a| a == "--demo");
    let simulated = env::args().any(|a| a == "--simulate-codex");
    let desktop = if demo_mode {
        demo()
    } else {
        let path = if simulated {
            PathBuf::from(":memory:")
        } else {
            database()?
        };
        open(path, simulated)?
    };
    let mut spec =
        AppSpec::without_init("Hoop", (1080., 800.), |s: &Desktop, cx| s.view(cx).into());
    spec.setup = Some(Desktop::start);
    spec.poll = Some(poll_desktop);
    spec.fonts = &[hoop_design::SERIF];
    spec.families = ("Geist Serif", "ui-monospace");
    spec.scenes = &[
        ("dark", |s| s.library.appearance = Appearance::Dark),
        ("light", |s| s.library.appearance = Appearance::Light),
        ("settings", |s| s.act(Action::Settings)),
        ("canvas", |s| s.act(Action::Open(ProjectId(1)))),
        ("comments", |s| {
            s.act(Action::Open(ProjectId(1)));
            s.act(Action::Comments);
        }),
        ("sort", |s| s.act(Action::ToggleSort)),
    ];
    spec.with_state(desktop)
        .on_focus(|s, focused, _| {
            if !focused {
                s.space(false);
            }
        })
        .on_key_capture(|s, e, tx| {
            if let Some(arrow) = arrow_key(e) {
                if let Some(due) = s.nudge(arrow, e.mods.shift, tx.clock()) {
                    tx.instant();
                    tx.wake_at(due);
                    return true;
                }
                return false;
            }
            let rune::Key::Text(t) = &e.key else {
                return false;
            };
            match t.as_str() {
                "," if e.mods.cmd => {
                    s.act(Action::Settings);
                    true
                }
                _ if !e.mods.ctrl && !e.mods.cmd && !e.mods.alt => s.shortcut(t, true),
                _ => false,
            }
        })
        .on_key_up_capture(
            |s, e, _| matches!(&e.key,rune::Key::Text(t) if t==" " && s.shortcut(t,false)),
        )
        .args(
            env::args()
                .skip(1)
                .filter(|a| a != "--demo" && a != "--simulate-codex"),
        )
        .run();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use hoop_core::library::LOCAL_USER;
    use hoop_core::{Camera, ScreenPoint};
    use hoop_design::board::{Gesture, Navigation};
    use hoop_ui::desktop::Route;
    use rune::{Env, Key, KeyEvent, Runtime};

    fn runtime() -> Runtime<Desktop> {
        let mut rt = Runtime::new(
            demo(),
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
            ScreenPoint { x: 450., y: 384. }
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
        assert_eq!(reopened.library.appearance, Appearance::System);
        assert_eq!(reopened.library.users[&LOCAL_USER].name, "Alma");
        drop(reopened);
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
        assert_eq!(reopened.library.appearance, Appearance::Dark);
        assert_eq!(
            reopened.library.entry(id).map(|p| p.camera),
            Some(Camera::default().pan(120., -300.))
        );
        drop(reopened);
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
        assert_eq!(rt.state.library.appearance, Appearance::Light);
        click(&mut rt, "dark");
        rt.set_system_dark(false);
        rt.frame(0.016);
        assert!(rt.state.library.appearance.dark(rt.env().system_dark));
        click(&mut rt, "system");
        assert!(!rt.state.library.appearance.dark(rt.env().system_dark));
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
        assert_eq!(rt.state.library.appearance, Appearance::Dark);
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
}
