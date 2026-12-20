# Local thread integration

Keep one `Codex::default()` on a background worker and use the `Integration` trait. Each public operation blocks the worker while it talks to Codex. The transport runs only local commands using the `codex` executable on PATH. On macOS, if the app launches without a CLI on PATH, Hoop also looks for the Codex CLI bundled in `/Applications/ChatGPT.app`.

Hoop first runs `codex app-server proxy`. The proxy forwards raw WebSocket frames to the existing control socket. If the proxy exits before initialization, Hoop can use a private `codex app-server --stdio` child for local history. This does not start, install or stop a persistent daemon. Dropping the client terminates the owned child, so keep it alive after sending. A private stdio turn can stop when Hoop exits.

`recent` requests up to 100 unarchived threads sorted by update time for the current account. A title falls back to the first line of the preview. `read` checks the exact thread ID, local account status, runtime state and latest persisted turn. The server may not yet have recorded work in another client. Concurrency checks cannot guarantee exclusive ownership.

`send` repeats the checks, resumes the same thread, verifies its ID, model and idle state, then submits a single text input. A turn ID confirms acceptance. When `thread/resume` returns the active writer conflict for that exact ID, Hoop submits the input once using `thread/queue/add`. The current writer can then pick it up without releasing its lock. This requires the experimental queue API. Hoop verifies the submission ID and the echoed client message ID before displaying **Queued**. Neither receipt confirms completion. Unknown delivery after a timeout or disconnection needs manual inspection in Codex. No turn is retried automatically. Each RPC times out after eight seconds. Requests for tools, credentials and approvals receive a method-not-found response. Hoop never grants permissions. Some actions therefore need to be completed in Codex.

Queue fields were checked with `codex app-server generate-json-schema --experimental` and two isolated Codex CLI 0.179.0-alpha.5.1 processes. Older servers without `thread/turns/list` cannot pass the busy check.

Run `cargo test -p hoop-integrations` for the Python 3 mock protocol tests. On Unix with Codex installed, `cargo test -p hoop-integrations -- --ignored` also tests read-only discovery through both local transports. This test uses an empty temporary home with cleared credentials and a private Unix socket. It sends no turns.
