use super::*;
use std::time::{Duration, Instant};

fn large_canvas(host: &Recorder) -> Result<Runtime<Desktop>, &'static str> {
    let mut rt = canvas(host)?;
    let mounted = rt.elements().len();
    host.requests.take();

    let edits = (2..10_000)
        .map(|n| {
            let origin = CanvasPoint {
                x: 2000. + f64::from(n % 100) * 400.,
                y: f64::from(n / 100) * 400.,
            };
            Ok(Edit::Create {
                name: format!("Frame {n}"),
                bounds: Bounds::new(origin, 200., 300.).map_err(|_| "bounds")?,
                content: String::new(),
            })
        })
        .collect::<Result<Vec<_>, &'static str>>()?;
    rt.update(|s, _| {
        assert!(s.library.commit(ProjectId(1), edits, "Grid", 2).is_some());
    });
    rt.frame(0.016);

    assert_eq!(rt.state.library.projects[0].project.next_number(), 10_000);
    assert_eq!(rt.elements().len(), mounted);
    assert!(rt.find("frame-1-0").is_some());
    assert!(rt.find("frame-1-9999").is_none());
    assert_eq!(host.requests.borrow().len(), 2);
    Ok(rt)
}

#[test]
fn offscreen_frames_cost_no_elements_or_preview_requests() -> Result<(), &'static str> {
    let host = Recorder::default();
    let mut rt = large_canvas(&host)?;
    host.requests.take();
    rt.wheel_event(WheelEvent::new(-2000., 0.).precise(true).at(60., 600.));
    rt.frame(0.016);
    assert!(rt.find("frame-1-0").is_none());
    assert!(rt.find("frame-1-100").is_some());
    let requests = host.requests.borrow();
    assert!(requests.iter().any(|r| r.id.number == 100));
    assert!(requests.len() <= 12);
    Ok(())
}

#[test]
#[ignore = "timed separately by scripts/check"]
fn desktop_pan_budget() -> Result<(), &'static str> {
    let mut rt = large_canvas(&Recorder::default())?;
    // Cross the retained surface on every wheel event. Include Rune input,
    // view construction, preview demand and layout, without a GPU or browser.
    let mut samples = [Duration::ZERO; 101];
    for i in 0..(samples.len() + 10) {
        let dx = if i % 2 == 0 { -400. } else { 400. };
        let start = Instant::now();
        rt.wheel_event(WheelEvent::new(dx, 0.).precise(true).at(60., 600.));
        rt.frame(0.016);
        let elapsed = start.elapsed();
        assert_eq!(
            rt.state.library.tabs.active().camera.origin().x,
            if dx < 0. { 400. } else { 0. }
        );
        if i >= 10 {
            samples[i - 10] = elapsed;
        }
    }
    samples.sort_unstable();
    let limit = Duration::from_secs_f64(1. / 60.);
    let p95 = samples[95];
    println!("10,000 frames: headless desktop pan p95 {p95:?} (budget {limit:?})");
    assert!(p95 < limit, "desktop pan exceeded one 60 Hz frame");
    Ok(())
}
