//! Wake Rune when the local agent has data.
use hoop_ui::desktop::Update;
use std::sync::mpsc;

pub struct Bridge {
    pub threads: Option<crate::threads::Worker>,
    requests: mpsc::Receiver<hoop_server::Request>,
}

impl Bridge {
    pub fn start(wake: rune::Waker, serve: bool, simulated: bool) -> Self {
        let (send, requests) = mpsc::sync_channel(32);
        let signal = wake.clone();
        let mut online = serve;
        if serve
            && let Err(e) = hoop_server::start(move |request| {
                if send.send(request).is_ok() {
                    wake()
                }
            })
        {
            online = false;
            eprintln!("Hoop: cannot start local MCP server: {e}");
        }
        Self {
            threads: online.then(|| {
                let provider = if simulated {
                    hoop_integrations::Codex::simulator(
                        std::env::var_os("HOOP_SIM_SCENARIO").map(Into::into),
                        std::env::var_os("HOOP_SIM_LOG").map(Into::into),
                    )
                } else {
                    hoop_integrations::Codex::default()
                };
                crate::threads::Worker::start(provider, signal)
            }),
            requests,
        }
    }
    pub fn poll(&mut self) -> Option<Update> {
        if let Some(response) = self.threads.as_ref().and_then(|w| w.poll()) {
            return Some(Box::new(move |s| {
                s.thread_response(response);
                true
            }));
        }
        let request = self.requests.try_recv().ok()?;
        Some(Box::new(move |s| {
            let mut relinked = None;
            let reply = s.agent_update(|library, host| {
                if host.save_failed() {
                    return request.recover(library);
                }
                request.apply(
                    library,
                    |change| {
                        if let hoop_core::library::Change::Link(id, _) = &change {
                            relinked = Some(*id);
                        }
                        host.save(change);
                    },
                    hoop_storage::local_project,
                )
            });
            if let Some(id) = relinked {
                s.thread_changed(id);
            }
            reply.finish(|destination| s.show_destination(destination));
            true
        }))
    }
}
