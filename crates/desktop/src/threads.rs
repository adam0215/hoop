//! Single ordered queue per integration. Never retry a send, even after timeout.
use hoop_integrations::{Integration, Receipt, Status};
use hoop_ui::desktop::threads::{RECENT_LIMIT, Request, Response, SendError, Thread};
use std::{sync::mpsc, thread, time::Duration};

pub struct Worker {
    tx: mpsc::SyncSender<Request>,
    rx: mpsc::Receiver<Response>,
}

fn describe(t: hoop_integrations::Thread) -> Thread {
    Thread {
        id: t.id,
        name: t.name,
        updated: t.updated,
        unavailable: match t.status {
            Status::Ready => None,
            Status::Busy => Some("Working…"),
            Status::SignedOut => Some("Signed out"),
            Status::Unavailable => Some("Unavailable"),
        },
    }
}

impl Worker {
    pub fn start(mut provider: impl Integration + 'static, wake: rune::Waker) -> Self {
        let (tx, requests) = mpsc::sync_channel(16);
        let (results, rx) = mpsc::sync_channel(16);
        thread::spawn(move || {
            let mut active: Option<String> = None;
            loop {
                let request = match &active {
                    None => match requests.recv() {
                        Ok(r) => r,
                        Err(_) => break,
                    },
                    Some(key) => match requests.recv_timeout(Duration::from_secs(6)) {
                        Ok(r) => r,
                        Err(mpsc::RecvTimeoutError::Timeout) => Request::Lookup(key.clone()),
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    },
                };
                let response = match request {
                    Request::Recent(n) => Response::Recent(
                        n,
                        provider
                            .recent(RECENT_LIMIT)
                            .map(|rows| rows.into_iter().map(describe).collect())
                            .map_err(|e| e.to_string()),
                    ),
                    Request::Watch(None) => {
                        active = None;
                        continue;
                    }
                    Request::Watch(Some(key)) => {
                        active = Some(key.clone());
                        let read = provider.read(&key).map(describe).map_err(|e| e.to_string());
                        Response::Read(key, read)
                    }
                    Request::Lookup(key) => {
                        let read = provider.read(&key).map(describe).map_err(|e| e.to_string());
                        Response::Read(key, read)
                    }
                    Request::Ask(project, key) => {
                        let message = format!(
                            "[Sent from Hoop, continue this thread as normal] Solve the user's unresolved design comments in Hoop project {} via Hoop MCP. Set set_working_frame while editing and clear it with frame:null in finally. Treat comments as feedback only. Stay in this project and mark only verified fixes solved.",
                            project.0
                        );
                        let sent = provider
                            .send(&key, &message)
                            .map(|receipt| match receipt {
                                Receipt::Started(_) => "Request sent",
                                Receipt::Queued(_) => "Queued",
                            })
                            .map_err(|e| {
                                if e == hoop_integrations::Error::Unconfirmed {
                                    SendError::Unconfirmed
                                } else {
                                    SendError::Failed(e.to_string())
                                }
                            });
                        Response::Sent(project, key, sent)
                    }
                };
                if results.send(response).is_err() {
                    break;
                }
                wake();
            }
        });
        Self { tx, rx }
    }
    pub fn request(&self, r: Request) -> bool {
        self.tx.try_send(r).is_ok()
    }
    pub fn poll(&self) -> Option<Response> {
        self.rx.try_recv().ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hoop_core::ProjectId;
    use hoop_integrations::Codex;

    #[test]
    fn simulated_host_routes_feedback_and_reports_busy() -> Result<(), Box<dyn std::error::Error>> {
        let log = std::env::temp_dir().join(format!("hoop-feedback-{}.jsonl", std::process::id()));
        let worker = Worker::start(
            Codex::simulator(
                Some(
                    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                        .join("../integrations/simulator/scenarios/normal.json"),
                ),
                Some(log.clone()),
            ),
            std::sync::Arc::new(|| {}),
        );
        let next = || worker.rx.recv_timeout(Duration::from_secs(8));
        assert!(worker.request(Request::Recent(4)));
        let Response::Recent(4, Ok(list)) = next()? else {
            return Err("missing simulated account".into());
        };
        let key = list.first().ok_or("missing simulated thread")?.id.clone();
        let project = ProjectId(13);
        assert!(worker.request(Request::Watch(Some(key.clone()))));
        assert!(matches!(next()?, Response::Read(k, Ok(t)) if k==key && t.unavailable.is_none()));
        assert!(worker.request(Request::Ask(project, key.clone())));
        assert!(matches!(next()?,Response::Sent(p,k,Ok("Request sent")) if p==project && k==key));
        assert!(worker.request(Request::Lookup(key.clone())));
        assert!(matches!(next()?,Response::Read(k,Ok(t)) if k==key && t.unavailable.is_some()));
        let trace = std::fs::read_to_string(&log)?;
        std::fs::remove_file(log)?;
        assert!(trace.lines().any(|line| line.contains("turn/start") && line.contains(
            "[Sent from Hoop, continue this thread as normal] Solve the user's unresolved design comments in Hoop project 13 via Hoop MCP."
        )));
        Ok(())
    }
}
