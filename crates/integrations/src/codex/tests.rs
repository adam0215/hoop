use super::*;

fn fake(mode: &str) -> Result<Codex, Error> {
    let mut cmd = Command::new("python3");
    let simulator = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("simulator");
    cmd.arg("-B")
        .arg(simulator.join("codex"))
        .args(["app-server", "--stdio"])
        .env_remove("HOOP_SIM_LOG")
        .env(
            "HOOP_SIM_SCENARIO",
            simulator.join("scenarios").join(format!("{mode}.json")),
        );
    Ok(Codex {
        session: Some(Session::connect(cmd, false)?),
        simulated: true,
    })
}

#[test]
fn private_stdio_handles_account_state_id_checks_and_busy_turns() -> Result<(), Error> {
    let mut client = fake("normal")?;
    let list = client.recent(5)?;
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].name, "Design review");
    assert_eq!(client.read("a")?.status, Status::Ready);
    assert_eq!(client.send("a", "Rows\nTwo")?, "turn-1");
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
    ] {
        assert_eq!(fake(mode)?.send("a", "Rows\nTwo"), Err(err), "{mode}");
    }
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
            simulated: false,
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
