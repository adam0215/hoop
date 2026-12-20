use crate::{Local, chrono_now, previews};
use hoop_core::library::{Details, Edit, Library, Provider, ThreadRef};
use hoop_core::{Bounds, CanvasPoint, FrameId, FramePoint, ProjectId};
use hoop_storage::date;
use hoop_ui::desktop::Desktop;

pub(crate) fn sample(preload: bool) -> Desktop {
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
