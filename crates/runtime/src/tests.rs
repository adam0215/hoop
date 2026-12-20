use super::{Pool, WORKER_TIMEOUT, Worker};
use serde_json::{Value, json};
use std::{
    process::Command,
    time::{Duration, Instant},
};

// Real pipes, no browser or project files. Block Node's event loop just
// like a synchronous checker, with a fallback exit if the test regresses.
fn fixture() -> Result<Worker, String> {
    Worker::spawn(Command::new("node").arg("-e").arg(
        r#"
        const {writeSync} = require('node:fs');
        const lines = require('node:readline').createInterface({input: process.stdin});
        let count = 0;
        lines.on('line', line => {
            const op = JSON.parse(line).op;
            count++;
            if (op === 'invalid') return writeSync(1, '{"error":"TS error"}\n');
            if (op === 'malformed') return writeSync(1, '{}\n');
            if (op === 'exit') process.exit(1);
            if (op === 'validate') writeSync(1, '{"data":');
            else writeSync(1, JSON.stringify({data: count}) + '\n');
            if (op === 'validate' || op === 'stop-reading') {
                Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 6000);
                process.exit(1);
            }
        });
    "#,
    ))
}

fn assert_timeout(first: &str, request: Value) -> Result<(), String> {
    let mut pool = Pool::default();
    assert_eq!(
        pool.call_with(&json!({"op":first}), WORKER_TIMEOUT, fixture)?,
        1
    );
    let start = Instant::now();
    let reply = pool.call_with(&request, Duration::from_millis(500), fixture);
    assert!(
        start.elapsed() < Duration::from_secs(3),
        "elapsed {:?}, reply {reply:?}",
        start.elapsed()
    );
    assert_eq!(reply, Err("Web worker timed out".into()));
    assert!(pool.worker.is_none());
    assert_eq!(pool.call_with(&json!({}), WORKER_TIMEOUT, fixture)?, 1);
    Ok(())
}

#[test]
fn idle_worker_can_clean_up_on_eof() -> Result<(), String> {
    let marker = std::env::temp_dir().join(format!("hoop-worker-{}", std::process::id()));
    let mut worker = Worker::spawn(
        Command::new("node")
            .arg("-e")
            .arg(
                r#"process.stdin.once('data',()=>console.log('{"data":true}'));
        process.stdin.on('end',()=>require('node:fs').writeFileSync(process.argv[1],'done'));"#,
            )
            .arg(&marker),
    )?;
    worker.send(&json!({}), Instant::now() + WORKER_TIMEOUT)?;
    drop(worker);
    assert_eq!(
        std::fs::read_to_string(&marker).as_deref().ok(),
        Some("done")
    );
    std::fs::remove_file(marker).map_err(|e| e.to_string())
}

#[test]
fn wall_timeout_interrupts_partial_reply_and_restarts() -> Result<(), String> {
    assert_timeout("ready", json!({"op":"validate"}))
}

#[test]
fn wall_timeout_interrupts_full_input_pipe_and_restarts() -> Result<(), String> {
    assert_timeout("stop-reading", json!({"source":"x".repeat(4 << 20)}))
}

#[test]
fn only_transport_failures_discard_the_worker() -> Result<(), String> {
    let mut pool = Pool::default();
    let mut call = |op| pool.call_with(&json!({"op":op}), WORKER_TIMEOUT, fixture);
    assert_eq!(call("invalid"), Err("TS error".into()));
    assert_eq!(call("ready")?, 2);
    assert!(call("malformed").is_err());
    assert_eq!(call("ready")?, 1);
    assert!(call("exit").is_err());
    assert_eq!(call("ready")?, 1);
    Ok(())
}
