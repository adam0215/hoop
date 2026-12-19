# Local thread integration

Keep one `Codex::default()` on a background worker and use the `Integration` trait. Each public operation blocks the worker while it talks to Codex. The transport runs only local commands using the `codex` executable on PATH.

Hoop first runs `codex app-server proxy`. The proxy forwards raw WebSocket frames to the existing control socket. If the proxy exits before initialization, Hoop can use a private `codex app-server --stdio` child for local history. This does not start, install or stop a persistent daemon. Dropping the client terminates the owned child, so keep it alive after sending. A private stdio turn can stop when Hoop exits.

`recent` requests up to 100 unarchived threads sorted by update time for the current account. A title falls back to the first line of the preview. `read` checks the exact thread ID, local account status, runtime state and latest persisted turn. The server may not yet have recorded work in another client. Concurrency checks cannot guarantee exclusive ownership.

`send` repeats the checks, resumes the same thread, verifies its ID, model and idle state, then submits a single text input. A returned turn ID confirms acceptance. It does not confirm completion. Unknown delivery after a timeout or disconnection needs manual inspection in Codex. No turn is retried automatically. Each RPC times out after eight seconds. Requests for tools, credentials and approvals receive a method-not-found response. Hoop never grants permissions. Some actions therefore need to be completed in Codex.

Protocol fields were checked with `codex app-server generate-json-schema` from Codex CLI 0.172.0-alpha.2. Older servers without `thread/turns/list` cannot pass the busy check.

Run `cargo test -p hoop-integrations` for the Python 3 mock protocol tests. On Unix with Codex installed, `cargo test -p hoop-integrations -- --ignored` also tests read-only discovery through both local transports. This test uses an empty temporary home with cleared credentials and a private Unix socket. It sends no turns.
