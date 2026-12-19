//! CPU budget for projection and culling only. Measure batched pans after warmup.
use hoop_core::{Bounds, Camera, CanvasPoint, Command, Error, Project, ProjectId, ThreadId};
use std::hint::black_box;
use std::time::{Duration, Instant};

#[test]
#[ignore = "timed in release by scripts/check"]
fn pan_budget() -> Result<(), Error> {
    for count in [100, 1_000, 10_000] {
        let mut project = Project::new(ProjectId(1), ThreadId(1));
        for n in 0..count {
            let origin = CanvasPoint {
                x: f64::from(n % 100) * 400.,
                y: f64::from(n / 100) * 800.,
            };
            project.execute(Command::Create {
                bounds: Bounds::new(origin, 380., 760.)?,
                name: None,
            })?;
        }
        let pan = |step: i32| -> Result<usize, Error> {
            let camera = Camera::new(
                CanvasPoint {
                    x: f64::from(step) * 8.,
                    y: 0.,
                },
                1.,
            )?;
            let viewport = camera.viewport(1440., 900.)?;
            Ok(black_box(&project)
                .scene()
                .visible(black_box(viewport))
                .inspect(|item| {
                    black_box(item);
                })
                .count())
        };
        assert_eq!(pan(0)?, if count == 100 { 4 } else { 8 });
        let mut samples = [Duration::ZERO; 101];
        for sample in &mut samples {
            let start = Instant::now();
            for step in 0..32 {
                black_box(pan(step)?);
            }
            *sample = start.elapsed() / 32;
        }
        samples.sort_unstable();
        let p95 = samples[95];
        let limit = Duration::from_micros(500);
        println!("{count} frames: p95 batch mean {p95:?} per pan (budget {limit:?})");
        assert!(p95 < limit, "{count} frames exceeded the culling budget");
    }
    Ok(())
}
