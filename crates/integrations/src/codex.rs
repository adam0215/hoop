use crate::{Error, Integration, Status, Thread, transport::Session};
use serde_json::{Value, json};
use std::{path::PathBuf, process::Command};

struct Simulation {
    scenario: Option<PathBuf>,
    log: Option<PathBuf>,
}

#[derive(Default)]
pub struct Codex {
    session: Option<Session>,
    simulation: Option<Simulation>,
}

fn command(proxy: bool) -> Command {
    let mut cmd = Command::new("codex");
    cmd.args(["app-server", if proxy { "proxy" } else { "--stdio" }]);
    cmd
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 256
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

fn account(conn: &mut Session) -> Result<bool, Error> {
    let auth = conn.call("account/read", json!({"refreshToken":false}))?;
    Ok(matches!(
        auth["account"]["type"].as_str(),
        Some("chatgpt" | "apiKey" | "amazonBedrock")
    ))
}

fn metadata(row: &Value, expected: Option<&str>, authenticated: bool) -> Result<Thread, Error> {
    let id = row["id"]
        .as_str()
        .filter(|id| valid_id(id))
        .ok_or(Error::Missing)?;
    if expected.is_some_and(|s| s != id) {
        return Err(Error::Missing);
    }
    let name = ["name", "preview"]
        .iter()
        .filter_map(|k| row[k].as_str())
        .map(str::trim)
        .find(|s| !s.is_empty())
        .unwrap_or("Untitled thread");
    let status = if !authenticated {
        Status::SignedOut
    } else {
        match row["status"]["type"].as_str() {
            Some("active") => Status::Busy,
            Some("idle" | "notLoaded")
                if row["ephemeral"] != true
                    && row["parentThreadId"].is_null()
                    && row["attachedToThreadId"].is_null()
                    && row["canAcceptDirectInput"] != false =>
            {
                Status::Ready
            }
            _ => Status::Unavailable,
        }
    };
    Ok(Thread {
        id: id.into(),
        name: name
            .lines()
            .next()
            .unwrap_or(name)
            .chars()
            .take(180)
            .collect(),
        updated: row["updatedAt"].as_i64().unwrap_or_default(),
        status,
    })
}

fn read(conn: &mut Session, id: &str) -> Result<Thread, Error> {
    if !valid_id(id) {
        return Err(Error::Missing);
    }
    let value = conn.call("thread/read", json!({"threadId":id,"includeTurns":false}))?;
    let mut thread = metadata(&value["thread"], Some(id), account(conn)?)?;
    if thread.status == Status::Ready {
        // A private stdio fallback may see another client's live thread as
        // "notLoaded". Inspect one persisted turn without loading its items.
        thread.status = match latest_status(conn, id) {
            Ok(status) => status,
            Err(Error::Unsupported | Error::Rejected) => Status::Unavailable,
            Err(e) => return Err(e),
        };
    }
    Ok(thread)
}

fn latest_status(conn: &mut Session, id: &str) -> Result<Status, Error> {
    let latest = conn.call(
        "thread/turns/list",
        json!({"threadId":id,"limit":1,"sortDirection":"desc","itemsView":"notLoaded"}),
    )?;
    let Some(turn) = latest["data"].as_array().ok_or(Error::Unsupported)?.first() else {
        return Ok(Status::Ready);
    };
    Ok(match turn["status"].as_str() {
        Some("inProgress") => Status::Busy,
        Some("completed" | "interrupted" | "failed") => Status::Ready,
        _ => Status::Unavailable,
    })
}

fn ready(thread: &Thread) -> Result<(), Error> {
    match thread.status {
        Status::Ready => Ok(()),
        Status::Busy => Err(Error::Busy),
        Status::SignedOut => Err(Error::SignedOut),
        Status::Unavailable => Err(Error::Unsupported),
    }
}

fn send(conn: &mut Session, id: &str, text: &str) -> Result<String, Error> {
    if text.trim().is_empty() || text.len() > 65536 {
        return Err(Error::Rejected);
    }
    ready(&read(conn, id)?)?;
    // Preserve the user's model, approval and sandbox configuration. Never
    // create a thread, fork, steer, or send on a different ID as a fallback.
    let resumed = conn.call("thread/resume", json!({"threadId":id,"excludeTurns":true}))?;
    ready(&metadata(&resumed["thread"], Some(id), true)?)?;
    if resumed["thread"]["status"]["type"] != "idle"
        || resumed["model"].as_str().is_none_or(str::is_empty)
    {
        return Err(Error::Unsupported);
    }
    let ack = conn
        .call(
            "turn/start",
            json!({
                "threadId":id, "input":[{"type":"text","text":text}]
            }),
        )
        .map_err(|e| {
            if matches!(e, Error::Offline | Error::Timeout) {
                Error::Unconfirmed
            } else {
                e
            }
        })?;
    match ack["turn"]["status"].as_str() {
        Some("inProgress" | "completed") => ack["turn"]["id"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .ok_or(Error::Unconfirmed),
        Some("failed" | "interrupted") => Err(Error::Rejected),
        _ => Err(Error::Unconfirmed),
    }
}

impl Codex {
    /// Use the repository simulator exclusively, including after a disconnection.
    /// No account, proxy, or installed Codex executable is consulted.
    pub fn simulator(scenario: Option<PathBuf>, log: Option<PathBuf>) -> Self {
        Self {
            session: None,
            simulation: Some(Simulation { scenario, log }),
        }
    }

    fn connect(&self) -> Result<Session, Error> {
        if let Some(sim) = &self.simulation {
            let mut cmd = Command::new("python3");
            cmd.args([
                "-B",
                concat!(env!("CARGO_MANIFEST_DIR"), "/simulator/codex"),
                "app-server",
                "--stdio",
            ]);
            // The simulator only needs its interpreter and explicit fixture files.
            cmd.env_clear();
            for key in ["PATH", "SystemRoot"] {
                if let Some(value) = std::env::var_os(key) {
                    cmd.env(key, value);
                }
            }
            if let Some(path) = &sim.scenario {
                cmd.env("HOOP_SIM_SCENARIO", path);
            }
            if let Some(path) = &sim.log {
                cmd.env("HOOP_SIM_LOG", path);
            }
            return Session::connect(cmd, false);
        }
        // Fall back only during discovery, never after an ambiguous acknowledgement.
        match Session::connect(command(true), true) {
            Ok(proxy) => Ok(proxy),
            Err(Error::Offline) => Session::connect(command(false), false),
            Err(e) => Err(e),
        }
    }

    fn run<T>(&mut self, f: impl FnOnce(&mut Session) -> Result<T, Error>) -> Result<T, Error> {
        if self.session.is_none() {
            self.session = Some(self.connect()?);
        }
        let result = f(self.session.as_mut().ok_or(Error::Offline)?);
        if matches!(result, Err(Error::Offline)) {
            self.session = None;
        }
        result
    }
}
impl Integration for Codex {
    fn recent(&mut self, limit: usize) -> Result<Vec<Thread>, Error> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        self.run(|conn| {
            let auth = account(conn)?;
            let list = conn.call(
                "thread/list",
                json!({
                    "limit":limit.min(100),"sortKey":"updated_at","sortDirection":"desc",
                    "archived":false,"currentAccountOnly":true
                }),
            )?;
            Ok(list["data"]
                .as_array()
                .ok_or(Error::Unsupported)?
                .iter()
                .filter_map(|row| metadata(row, None, auth).ok())
                .take(limit.min(100))
                .collect())
        })
    }
    fn read(&mut self, id: &str) -> Result<Thread, Error> {
        self.run(|conn| read(conn, id))
    }
    fn send(&mut self, id: &str, text: &str) -> Result<String, Error> {
        self.run(|conn| send(conn, id, text))
    }
}

#[cfg(test)]
mod tests;
