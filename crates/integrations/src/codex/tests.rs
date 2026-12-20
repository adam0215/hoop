use super::*;

fn fake(mode: &str) -> Result<Codex, Error> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("simulator/scenarios")
        .join(format!("{mode}.json"));
    let mut client = Codex::simulator(Some(path), None);
    client.session = Some(client.connect()?);
    Ok(client)
}

#[test]
fn private_stdio_handles_account_state_id_checks_and_busy_turns() -> Result<(), Error> {
    let mut client = fake("normal")?;
    let list = client.recent(5)?;
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].name, "Design review");
    assert_eq!(client.read("a")?.status, Status::Ready);
    assert_eq!(
        client.send("a", "Rows\nTwo")?,
        Receipt::Started("turn-1".into())
    );
    assert_eq!(client.read("a")?.status, Status::Busy);
    assert_eq!(client.send("a", " "), Err(Error::Rejected));
    let history = client.session.as_mut().ok_or(Error::Offline)?.call(
        "thread/turns/list",
        json!({"threadId":"a","itemsView":"full"}),
    )?;
    assert_eq!(
        history["data"][0]["items"][0]["content"][0]["text"],
        "Rows\nTwo"
    );
    assert_eq!(fake("saved-busy")?.read("a")?.status, Status::Busy);
    assert_eq!(fake("signed-out")?.read("a")?.status, Status::SignedOut);
    for (mode, err) in [
        ("other", Error::Missing),
        ("wrong-resume", Error::Missing),
        ("signed-out", Error::SignedOut),
        ("busy", Error::Busy),
        ("read-only", Error::Unsupported),
        ("saved-busy", Error::Busy),
        ("raced", Error::Busy),
        ("disconnected", Error::Unconfirmed),
        ("blocked", Error::Rejected),
        ("resume-blocked", Error::Rejected),
        ("wrong-writer", Error::Rejected),
        ("queue-disconnected", Error::Unconfirmed),
        ("queue-mismatch", Error::Unconfirmed),
    ] {
        assert_eq!(fake(mode)?.send("a", "Rows\nTwo"), Err(err), "{mode}");
    }
    Ok(())
}

#[test]
fn active_writer_receives_one_queued_message_and_no_direct_turn() -> Result<(), Error> {
    let mut client = fake("writer")?;
    assert_eq!(
        client.send("a", "Review")?,
        Receipt::Queued("queued-1".into())
    );
    let conn = client.session.as_mut().ok_or(Error::Offline)?;
    let queue = conn.call("thread/queue/list", json!({"threadId":"a"}))?;
    assert_eq!(queue["data"].as_array().map(Vec::len), Some(1));
    assert_eq!(
        queue["data"][0]["input"],
        json!([{"type":"text","text":"Review"}])
    );
    let turns = conn.call("thread/turns/list", json!({"threadId":"a"}))?;
    assert_eq!(turns["data"], json!([]));
    Ok(())
}

#[cfg(unix)]
#[test]
#[ignore = "requires installed Codex CLI and access to a private Unix socket"]
fn disposable_codex_reads_stdio_and_proxy() -> Result<(), Box<dyn std::error::Error>> {
    use std::{fs, os::unix::fs::DirBuilderExt, thread, time::Duration};
    let home = std::env::temp_dir().join(format!("hoop-test-{}", std::process::id()));
    fs::DirBuilder::new().mode(0o700).create(&home)?;
    let socket = home.join("test.sock");
    let isolated = || {
        let mut cmd = Command::new("codex");
        cmd.env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("HOME", &home)
            .env("CODEX_HOME", &home)
            .current_dir(&home)
            .arg("app-server");
        cmd
    };
    let inspect = |cmd: Command, proxy: bool| -> Result<(), Error> {
        let mut session = Session::connect(cmd, proxy)?;
        assert!(!account(&mut session)?);
        let mut client = Codex {
            simulation: None,
            session: Some(session),
        };
        assert!(client.recent(4)?.is_empty());
        Ok(())
    };
    let mut cmd = isolated();
    cmd.arg("--stdio");
    inspect(cmd, false)?;
    let mut host = isolated()
        .args(["--listen", &format!("unix://{}", socket.display())])
        .spawn()?;
    for _ in 0..100 {
        if socket.exists() {
            break;
        }
        thread::sleep(Duration::from_millis(50));
    }
    let mut cmd = isolated();
    cmd.args(["proxy", "--sock"]).arg(&socket);
    let result = inspect(cmd, true);
    let _ = host.kill();
    host.wait()?;
    fs::remove_dir_all(&home)?;
    result?;
    Ok(())
}

#[test]
fn simulator_protocol_contract() -> std::io::Result<()> {
    let simulator = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("simulator");
    let status = Command::new("python3")
        .arg("-B")
        .arg(simulator.join("test_simulator.py"))
        .status()?;
    assert!(status.success());
    Ok(())
}
