use super::cache::reduce;
use super::*;
use hoop_core::Iteration;
use hoop_storage::PreviewCache;
use std::time::Duration;

fn job() -> Job {
    Job {
        request: PreviewRequest {
            id: FrameId {
                project: hoop_core::ProjectId(1),
                number: 0,
            },
            layout: (128, 128),
            target: (64, 64),
            iteration: Iteration(1),
        },
        source: Metadata::default(),
    }
}

fn make(request: PreviewRequest) -> Option<Job> {
    Some(Job { request, ..job() })
}

#[test]
fn pan_replaces_pending_work_and_ignores_late_replies() -> Result<(), &'static str> {
    let [a, b, c, d] = [1, 2, 3, 4].map(|n| {
        let mut r = job().request;
        r.id.number = n;
        r
    });
    let mut plan = Plan::default();
    plan.replace(&[a, b, c], make);
    let old = plan.next_lookup().ok_or("a")?;
    assert_eq!(old.request, a);
    plan.replace(&[c, b, d], make);
    assert!(!plan.current(&old));
    let kept = plan.next_lookup().ok_or("c")?;
    assert_eq!(kept.request, c);
    plan.replace(&[d, c, b, a], make);
    assert!(plan.current(&kept));
    assert!(!plan.current(&old));
    assert_eq!(plan.next_lookup().ok_or("d")?.request, d);
    for task in plan.tasks.values_mut() {
        task.stage = Stage::Render;
    }
    plan.replace(&[b, c, d], make);
    let first = plan.batch(2).ok_or("batch")?;
    assert_eq!(
        first.iter().map(|(j, _)| j.request).collect::<Vec<_>>(),
        [b, c]
    );
    let mut zoom = d;
    zoom.target = (128, 128);
    plan.replace(&[zoom], make);
    assert!(plan.batch(4).is_none());
    let running = plan.next_lookup().ok_or("zoom")?;
    plan.replace(&[], make);
    assert!(!plan.current(&running));
    Ok(())
}

#[test]
fn new_center_blocks_a_previous_edge_miss_until_lookup() -> Result<(), &'static str> {
    let mut plan = Plan::default();
    let edge = job().request;
    let mut center = edge;
    center.id.number = 1;
    plan.replace(&[edge], make);
    plan.tasks.get_mut(&edge).ok_or("edge")?.stage = Stage::Render;
    plan.replace(&[center, edge], make);
    assert!(plan.batch(4).is_none());
    assert_eq!(plan.next_lookup().ok_or("missing center")?.request, center);
    assert!(plan.batch(4).is_none());
    plan.tasks.get_mut(&center).ok_or("center")?.stage = Stage::Render;
    assert_eq!(plan.batch(1).ok_or("batch")?[0].0.request, center);
    Ok(())
}

#[test]
fn promoting_a_tab_replays_a_cache_hit_during_validation() -> Result<(), &'static str> {
    let mut plan = Plan::default();
    let r = job().request;
    plan.speculative.push_back(r);
    plan.tasks.insert(r, Task::new(job()));
    let hover = plan.next_lookup().ok_or("hover")?;
    plan.tasks.get_mut(&r).ok_or("hit")?.stage = Stage::Checking;
    plan.replace(&[r], make);
    assert!(!plan.current(&hover));
    assert_eq!(plan.next_lookup().ok_or("foreground")?.request, r);
    assert!(plan.speculative.is_empty());
    Ok(())
}

#[test]
fn reduced_preview_averages_samples_including_odd_edges() {
    let source = (0..9).flat_map(|i| [i * 4; 4]).collect();
    assert_eq!(
        reduce(source, (3, 3), (2, 2)),
        [[8; 4], [14; 4], [26; 4], [32; 4]].concat()
    );
}

#[test]
fn cache_tracks_library_program_and_dimensions() {
    let mut job = job();
    let original = job.key(1);
    assert_ne!(original, job.key(2));
    job.source.content = "export default () => <div/>".into();
    assert_ne!(original, job.key(1));
    job.source.content = "".into();
    job.source
        .dependencies
        .insert("tokens.ts".into(), "export const tone = 'red'".into());
    assert_ne!(original, job.key(1));
    job.source.dependencies.clear();
    job.request.target = (32, 32);
    assert_ne!(original, job.key(1));
    job.request.target = (64, 64);
    job.request.layout.0 = 129;
    assert_ne!(original, job.key(1));
    job.request.layout.0 = 128;
    job.request.iteration = Iteration(2);
    assert_ne!(original, job.key(1));
}

#[test]
fn stale_hit_is_provisional_until_the_renderer_runs() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::temp_dir().join(format!("hoop-stale-{}.sqlite", std::process::id()));
    let mut db = PreviewCache::open(&path)?;
    let mut job = job();
    job.source.content = "import Swatch from '../components/Swatch'; export default Swatch".into();
    job.source.dependencies.insert(
        "components/Swatch.tsx".into(),
        "export default () => <div className='h-screen' style={{background:'red'}}/>".into(),
    );
    let key = job.key(1);
    db.put(key, &vec![0; 64 * 64 * 4])?;
    drop(db);
    let copy = path.clone();
    let mut worker = Worker::spawn(Default::default(), vec![job], move || {
        Some(Cache {
            library: 1,
            db: PreviewCache::open(&copy).ok()?,
        })
    });
    let timeout = Duration::from_secs(30);
    let cached = worker.ready.recv_timeout(timeout)?;
    assert!(cached.provisional && cached.image.is_some());
    assert!(worker.ready.try_recv().is_err());
    worker.poll(true);
    let checked = worker.ready.recv_timeout(timeout)?;
    assert!(!checked.provisional && checked.image.is_some());

    // The worker delivers before writing. Wait for the queue to close,
    // then reopen and verify that the stale transparent pixels are gone.
    worker.queue.lock().closed = true;
    worker.queue.changed.notify_all();
    assert!(matches!(
        worker.ready.recv_timeout(timeout),
        Err(mpsc::RecvTimeoutError::Disconnected)
    ));
    let db = PreviewCache::open(&path)?;
    assert_eq!(
        db.get(key, 64 * 64 * 4),
        Some([255, 0, 0, 255].repeat(64 * 64))
    );
    drop(db);
    std::fs::remove_file(path)?;
    Ok(())
}
