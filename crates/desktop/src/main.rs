//! Native composition root. The optional demo never reads or writes real projects.
use hoop_core::library::{Appearance, Change, Details, Edit, Library, Provider, ThreadRef};
use hoop_core::{Bounds, CanvasPoint, FrameId, FramePoint, ProjectId, TabId};
use hoop_design::chrome::{Action, Controls};
use hoop_storage::{Canvases, Store, date, local_project};
use hoop_ui::desktop::{Arrow, Desktop, Host};
use rune::AppSpec;
use std::{
    env, fs,
    path::PathBuf,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, Sender, TryRecvError, channel},
    },
    thread,
};

mod bridge;
mod previews;
mod startup;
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

type Restored = (Canvases, Option<previews::Worker>);

#[derive(Default)]
struct Local {
    status: Arc<SaveStatus>,
    restore: Option<Receiver<Result<Restored, String>>>,
    previews: std::cell::OnceCell<previews::Worker>,
    preview_cache: Option<u64>,
    connecting: Option<Receiver<bridge::Bridge>>,
    bridge: Option<bridge::Bridge>,
    simulated: bool,
    updates: Option<Sender<Change>>,
    writer: Option<thread::JoinHandle<()>>,
}
impl Host for Local {
    fn web(&self, req: hoop_ui::desktop::WebRequest) -> bool {
        self.bridge.as_ref().is_some_and(|b| b.web(req))
    }
    fn start(&mut self, wake: rune::Waker) {
        let _ = self.status.wake.set(wake.clone());
        let serve = self.updates.is_some();
        let simulated = self.simulated;
        let (tx, rx) = channel();
        self.connecting = Some(rx);
        // Binding the MCP socket and starting the provider worker
        // must not delay the first paint.
        thread::spawn(move || {
            let bridge = bridge::Bridge::start(wake.clone(), serve, simulated);
            if tx.send(bridge).is_ok() {
                wake();
            }
        });
    }
    fn poll(&mut self) -> Option<hoop_ui::desktop::Update> {
        // No MCP command may observe an incomplete library.
        if let Some(restore) = &self.restore {
            let result = match restore.try_recv() {
                Err(TryRecvError::Empty) => return None,
                Err(TryRecvError::Disconnected) => Err("Storage worker stopped".into()),
                Ok(data) => data.map(|(canvases, worker)| {
                    if let Some(worker) = worker {
                        self.previews = worker.into();
                    }
                    canvases
                }),
            };
            if result.is_err() {
                self.connecting = None;
                self.bridge = None;
            }
            self.restore = None;
            return Some(Box::new(move |s| match result {
                Ok(data) => {
                    data.install(&mut s.library);
                    // Navigation and cameras belong to the index. Repaint the
                    // current tab without replaying a stale open over user input.
                    matches!(s.route(), hoop_ui::desktop::Route::Canvas(_))
                }
                Err(error) => {
                    eprintln!("Hoop: cannot load canvases: {error}");
                    s.restore_failed();
                    true
                }
            }));
        }
        if let Some(previews) = self.previews.get_mut()
            && let Some(update) = previews.poll(self.status.wake.get().is_some())
        {
            return Some(update);
        }
        if let Some(rx) = &self.connecting {
            self.bridge = Some(rx.try_recv().ok()?);
            self.connecting = None;
            return Some(Box::new(Desktop::connected));
        }
        self.bridge.as_mut()?.poll()
    }
    fn request(
        &self,
        entry: &hoop_core::library::Entry,
        request: hoop_ui::desktop::PreviewRequest,
    ) {
        // A restored worker already owns the first viewport. Defer ordinary
        // jobs until the window opens, including CPU-first launches on Linux.
        if self.status.wake.get().is_some() {
            self.previews
                .get_or_init(|| previews::Worker::start(self.status.clone(), self.preview_cache))
                .request(entry, request);
        }
    }
    fn request_visible(
        &self,
        entry: &hoop_core::library::Entry,
        requests: &[hoop_ui::desktop::PreviewRequest],
    ) {
        if requests.is_empty() {
            self.clear_visible();
        } else if self.status.wake.get().is_some() {
            self.previews
                .get_or_init(|| previews::Worker::start(self.status.clone(), self.preview_cache))
                .visible(entry, requests);
        }
    }

    fn clear_visible(&self) {
        if let Some(worker) = self.previews.get() {
            worker.clear();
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
        if self.preview_cache.is_some()
            && let Change::Workspace(_, _, rows) = &change
            && !rows.is_empty()
        {
            self.previews
                .get_or_init(|| previews::Worker::start(self.status.clone(), self.preview_cache))
                .published(rows);
        }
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

/// Start I/O before Rune enters the native event loop. The initializer
/// only joins the index read, leaving canvas restoration on the same worker.
fn launch(
    path: impl FnOnce() -> std::io::Result<PathBuf> + Send + 'static,
    simulated: bool,
    staged: bool,
) -> impl FnOnce() -> Result<Desktop, Box<dyn std::error::Error>> {
    let (tx, rx) = channel();
    let (ready, start) = channel();
    let status = Arc::new(SaveStatus::default());
    let worker_status = status.clone();
    let (complete, canvases) = channel();
    let writer = thread::spawn(move || {
        let store = match path().and_then(|path| Store::open(path).map_err(std::io::Error::other)) {
            Ok(store) => store,
            Err(e) => {
                let _ = ready.send(Err(e.to_string()));
                return;
            }
        };
        rune::marks::mark("hoop.storage.open");
        let eager = cfg!(target_os = "macos") && staged && !simulated;
        let preview_cache = if staged && !simulated && !cfg!(test) {
            store.file_path().map(previews::library_key)
        } else {
            None
        };
        let mut published = false;
        let mut previews = None;
        let result = store
            .load_with_previews(
                |library| {
                    rune::marks::mark("hoop.index.ready");
                    published = ready.send(Ok((library, preview_cache))).is_ok();
                },
                |project, metadata, camera| {
                    if eager {
                        previews = previews::Worker::restore(
                            worker_status.clone(),
                            preview_cache,
                            project,
                            metadata,
                            camera,
                        );
                    }
                },
            )
            .map(|canvases| (canvases, previews))
            .map_err(|e| e.to_string());
        if !published {
            if let Err(e) = result {
                let _ = ready.send(Err(e));
            }
            return;
        }
        if complete.send(result).is_ok()
            && let Some(wake) = worker_status.wake.get()
        {
            wake();
        }
        if let Err(e) = store.writer(&rx) {
            worker_status.fail();
            eprintln!("Hoop: save failed: {e}");
            // Keep exclusive ownership until shutdown. Later changes may depend
            // on the failed write, so never replay them.
            rx.iter().for_each(drop);
        }
    });
    move || {
        rune::marks::mark("hoop.index.wait");
        let (mut library, preview_cache) = start.recv()??;
        rune::marks::mark("hoop.index.installed");
        let restore = if staged {
            Some(canvases)
        } else {
            canvases.recv()??.0.install(&mut library);
            None
        };
        Ok(Desktop::new(
            library,
            Box::new(Local {
                status,
                restore,
                simulated,
                updates: Some(tx),
                writer: Some(writer),
                bridge: None,
                connecting: None,
                previews: Default::default(),
                preview_cache,
            }),
        ))
    }
}

#[cfg(test)]
fn open(path: PathBuf, simulated: bool) -> Result<Desktop, Box<dyn std::error::Error>> {
    launch(move || Ok(path), simulated, false)()
}

fn sample(preload: bool) -> Desktop {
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
        library.add(Details {
            name: title.into(),
            created,
            date: date(created),
            thread: ThreadRef::new(
                if n % 2 == 0 {
                    Provider::Codex
                } else {
                    Provider::ClaudeCode
                },
                &format!("thread-{}", n + 1),
            ),
        });
    }
    let id = ProjectId(1);
    let files = hoop_core::workspace::Files::from([
        (
            "components/Action.tsx".into(),
            include_str!("demo/button.tsx").into(),
        ),
        (
            "tokens/palette.tsx".into(),
            include_str!("demo/palette.tsx").into(),
        ),
    ]);
    let source = |i: usize, version: u32| {
        include_str!("demo/print.tsx")
            .replace("EDITION", ["orbit", "tide", "fold"][i])
            .replace("ITERATION", &version.to_string())
            .replace(
                "LOCAL",
                if i == 1 {
                    "overrides={{radius: 6}}"
                } else {
                    ""
                },
            )
    };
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
                content: source(i, if i == 0 { 1 } else { 3 }),
            })
        })
        .collect();
    if let Some(mut rows) = library.stage(
        id,
        edits,
        "Explore three cover directions",
        chrono_now() - 86000,
    ) {
        for row in &mut rows {
            row.meta.dependencies = files.clone();
            row.meta.breakpoints = vec![280, 480, 640];
        }
        library.publish(id, rows, Some(files));
    }
    for (version, message) in [(2, "Add overlapping rings"), (3, "Increase density")] {
        library.commit(
            id,
            vec![Edit::Update {
                id: FrameId {
                    project: id,
                    number: 0,
                },
                name: None,
                bounds: None,
                content: Some(source(0, version)),
            }],
            message,
            chrono_now() - 86000 + i64::from(version) * 10000,
        );
    }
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
            FramePoint { x: 32., y: 100. },
            None,
            body,
            chrono_now() - 3600 * (3 - number as i64),
        );
    }
    let mut desktop = Desktop::new(library, Box::new(Local::default()));
    if preload {
        previews::preload(&mut desktop);
    }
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
    let (activity, expiry) = s.tick_activity();
    if let Some(after) = expiry {
        tx.wake_at(now + after as f64);
    }
    if let Some(next) = s.tick_web(now) {
        tx.wake_at(next);
    }
    let tip = s.tips().tick(now, tx);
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
    changed || flight || expired || tip || activity
}

fn main() {
    let start = std::time::Instant::now();
    rune::promote_launch_qos();
    if env::var_os("HOOP_STARTUP_TRACE").is_some() {
        rune::marks::mark_at("hoop.main", start);
        if let Some(age) = rune::process_age()
            && let Some(process) = std::time::Instant::now().checked_sub(age)
        {
            rune::marks::mark_at("hoop.process", process);
        }
    }
    #[cfg(target_os = "macos")]
    if env::args_os().len() == 1 {
        startup::prime_fonts();
    }
    startup::prefetch();
    let mut args: Vec<_> = env::args().skip(1).collect();
    let demo_mode = args.iter().any(|a| a == "--demo");
    let simulated = args.iter().any(|a| a == "--simulate-codex");
    args.retain(|a| a != "--demo" && a != "--simulate-codex");
    // Scenes and headless scripts may access a canvas before the first poll.
    let startup = (!demo_mode).then(|| {
        launch(
            move || {
                if simulated {
                    Ok(PathBuf::from(":memory:"))
                } else {
                    database()
                }
            },
            simulated,
            args.is_empty(),
        )
    });
    let renderer = startup::prepare();
    let mut spec =
        AppSpec::without_init("Hoop", hoop_ui::desktop::INITIAL_SIZE, |s: &Desktop, cx| {
            s.view(cx).into()
        });
    // Scripted runtimes can skip on_ready entirely.
    if !args.is_empty() {
        spec.setup = Some(Desktop::start);
    }
    spec.poll = Some(poll_desktop);
    spec.fonts = &[hoop_design::SERIF];
    spec.families = ("Geist Serif", "ui-monospace");
    spec.scenes = &[
        ("dark", |s| {
            let _ = s.library.set_appearance(Appearance::Dark);
        }),
        ("empty", |s| {
            let mut library = Library::default();
            library.register("Alma Lind");
            *s = Desktop::new(library, Box::new(Local::default()));
        }),
        ("new", |s| s.act(Action::New)),
        ("light", |s| {
            let _ = s.library.set_appearance(Appearance::Light);
        }),
        ("settings", |s| s.act(Action::Settings)),
        ("canvas", |s| s.act(Action::Open(ProjectId(1)))),
        ("working", |s| {
            let project = ProjectId(1);
            s.act(Action::Open(project));
            s.library
                .work(project, Some(FrameId { project, number: 1 }), chrono_now());
        }),
        ("tabs", |s| {
            use hoop_design::tabs::{Action as TabAction, Controls as TabControls};
            s.act(Action::Open(ProjectId(1)));
            for i in 2..=5 {
                s.tab_action(TabAction::Add);
                s.act(Action::Open(ProjectId(i)));
                s.tab_action(TabAction::Select(TabId(1)));
            }
        }),
        ("comments", |s| {
            s.act(Action::Open(ProjectId(1)));
            s.act(Action::Comments);
        }),
        ("sort", |s| s.act(Action::ToggleSort)),
    ];
    let preload = !args.is_empty();
    let app = spec
        .with_init(move || match startup {
            None => sample(preload),
            Some(init) => {
                let mut desktop = init().unwrap_or_else(|error| {
                    eprintln!("Hoop: could not open library: {error}");
                    std::process::exit(1)
                });
                // Pick up finished previews without waiting for any pending I/O.
                desktop.poll();
                desktop
            }
        })
        .titlebar(rune::Titlebar::new(hoop_design::tabs::HEIGHT))
        .on_focus(|s, focused, _| {
            if !focused {
                s.space(false);
                s.blur_web();
            }
        })
        .on_key_capture(|s, e, tx| {
            use hoop_design::live::{Input, LiveControls};
            use rune::Key;
            if matches!(e.key, Key::Tab) && !e.mods.ctrl && !e.mods.cmd && s.toggle_canvas_ui() {
                tx.instant();
                return true;
            }
            if s.playing().is_some() && !e.mods.cmd && !e.mods.ctrl {
                let input = match &e.key {
                    Key::Escape => {
                        s.stop();
                        return true;
                    }
                    _ if !s.web_focused() => return false,
                    Key::Text(t) => Input::Text(t.clone()),
                    Key::Enter => Input::Key("Enter"),
                    Key::Backspace => Input::Key("Backspace"),
                    Key::Delete => Input::Key("Delete"),
                    Key::Left => Input::Key("ArrowLeft"),
                    Key::Right => Input::Key("ArrowRight"),
                    Key::Up => Input::Key("ArrowUp"),
                    Key::Down => Input::Key("ArrowDown"),
                    Key::Home => Input::Key("Home"),
                    Key::End => Input::Key("End"),
                    Key::PageUp => Input::Key("PageUp"),
                    Key::PageDown => Input::Key("PageDown"),
                    Key::Insert
                    | Key::PrintScreen
                    | Key::CapsLock
                    | Key::NumLock
                    | Key::ScrollLock
                    | Key::ModeChange
                    | Key::GroupNext
                    | Key::Pause
                    | Key::Tab
                    | Key::Command(_)
                    | Key::Function(_)
                    | Key::ContextMenu
                    | Key::Modifier { .. }
                    | Key::Media(_)
                    | Key::BrowserBack
                    | Key::BrowserForward
                    | _ => return false,
                };
                s.web_input(input);
                tx.request_poll();
                return true;
            }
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
        .cpu_first(renderer())
        .args(args);
    let app = if preload {
        app
    } else {
        // Leave the launch turn to the index and first frame. Starting MCP
        // and the provider thread competes with CPU painting on Linux.
        let mut handle = Some(app.handle());
        app.on_ready(move |_| {
            if let Some(handle) = handle.take() {
                let signal = handle.clone();
                handle.update_if(move |s, _| {
                    s.start(Arc::new(move || signal.wake()));
                    s.poll()
                });
            }
        })
    };
    app.on_quit(|_, _| {
        // Report after launch so diagnostic I/O cannot slow first paint.
        let marks = rune::marks::marks();
        if let Some(&(_, start)) = marks.iter().find(|(key, _)| *key == "hoop.main") {
            let process = marks
                .iter()
                .find(|(key, _)| *key == "hoop.process")
                .map(|(_, time)| *time);
            for (key, time) in marks {
                if key == "hoop.process" {
                    continue;
                }
                if matches!(
                    key,
                    "frame.first.on_display" | "frame.first.cpu" | "window.shown"
                ) && let Some(origin) = process
                {
                    let total = time.saturating_duration_since(origin).as_secs_f64() * 1000.;
                    eprintln!("Hoop process {total:8.2} ms  {key}");
                }
                let ms = time.saturating_duration_since(start).as_secs_f64() * 1000.;
                eprintln!("Hoop startup {ms:8.2} ms  {key}");
            }
        }
    })
    .run();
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
    fn tab_switch_before_canvas_restore_keeps_the_latest_view()
    -> Result<(), Box<dyn std::error::Error>> {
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
            bounds: Bounds::new(CanvasPoint { x: 25., y: 120. }, 100., 100.)
                .map_err(|_| "bounds")?,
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
        desktop.agent_update(|lib, _| {
            lib.apply_tab(Command::Order(&[TabId(3), TabId(2), TabId(1)]))
        })?;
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
}
