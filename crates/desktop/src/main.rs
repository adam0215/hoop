//! Native composition root. The optional demo never reads or writes real projects.
use hoop_core::{
    FrameId, ProjectId, TabId,
    library::{Appearance, Library},
};
use hoop_design::chrome::{Action, Controls};
use hoop_ui::desktop::{Arrow, Desktop};
use rune::AppSpec;
use std::sync::Arc;
use std::{env, path::PathBuf};

mod bridge;
mod demo;
mod local;
mod previews;
mod startup;
#[cfg(test)]
mod tests;
mod threads;

use demo::sample;
use local::{Local, database, launch};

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
