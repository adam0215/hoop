# Codex App Server simulator

Use the Python 3 standard library to exercise the protocol subset used by Hoop. Each process starts with fresh in-memory state. The simulator never consults a Codex account, executes requests, calls MCP or generates a model reply. A test harness can observe accepted turns and perform separate actions.

## Run a scenario

From this directory, launch the executable with a scenario and a fresh trace path.

```sh
HOOP_SIM_SCENARIO="$PWD/scenarios/review.json" \
HOOP_SIM_LOG="$PWD/review.jsonl" \
./codex app-server --stdio <<'JSONL'
{"id":1,"method":"initialize","params":{"clientInfo":{"name":"tester","version":"1"}}}
{"method":"initialized"}
{"id":2,"method":"thread/list","params":{"limit":5}}
JSONL
```

Both environment variables are optional and require absolute paths if set. The launcher accepts one JSON message per line. Its only supported service is stdio. The command `app-server proxy` exits immediately with code 1, enabling a client's local fallback path. Limit any PATH override to the command under test. Prefer the explicit simulator executable to ensure that no real Codex installation is invoked.

With logging enabled, each line appended to the trace is a JSON object such as `{"direction":"in","message":{"method":"initialized"}}`. The direction is relative to the simulator. The trace contains full inputs, responses, server requests and notifications. Use synthetic data. To verify acceptance, match an incoming `turn/start` ID to the outgoing result containing a turn ID. Receiving a request alone does not confirm acceptance.

## Scenario format

```json
{
  "account": {"type": "chatgpt"},
  "threads": [
    {"id": "a", "name": "Design review", "updatedAt": 100, "status": {"type": "idle"}},
    {"id": "b", "preview": "Original prompt", "updatedAt": 90, "turns": [
      {"id": "old", "status": "completed", "items": []}
    ]}
  ],
  "completeAfterMs": 1500,
  "faults": {
    "thread/read": [{}, {"wrongId": true}, {"delayMs": 100}],
    "thread/resume": {"race": true}
  }
}
```

- Omit `account` to simulate a ChatGPT login. Set it to `null` for signed-out tests.
- Omit `threads` for the default idle thread `a` named Design review. Supply an empty array for an empty account. Each row has a unique ID and optional App Server metadata. History starts oldest first. Set `canAcceptDirectInput` to false for a read-only thread. Supported statuses include `idle`, `notLoaded`, `active` and `systemError`.
- `completeAfterMs` defaults to 1000. Set it to `null` to stay busy indefinitely. A successful turn records the input text, updates recency, publishes the active status, acknowledges the turn and emits `turn/started`. The simulator emits `turn/completed` and idle status when the delay expires. Keep stdin open to receive delayed events.
- A fault object applies to every call of its method. An array applies one object per invocation, then returns to normal. An empty object leaves that call unchanged.

| Fault | Effect |
| --- | --- |
| `delayMs` | Delay the operation, allowing subsequent requests to overtake it |
| `offline` | Disconnect before replying |
| `blocked` | Return a rejection |
| `writer` | Simulate another session holding the thread on resume. The `writer.json` scenario accepts queued messages and retains them for inspection via `thread/queue/list` |
| `wrongId` | Return another ID on read, resume, writer conflict or queue acknowledgement |
| `race` | Change the target to active during a thread operation |
| `approval` | Issue an approval request during turn submission, sharing the request ID. Continue only on a method-not-found reply |

## Extend and test

Import `Simulator` from `app_server` when this directory is on the Python module search path. For example, this uses virtual time to test the complete lifecycle without waiting.

```python
from app_server import Simulator

server = Simulator({"completeAfterMs": 25})
server.receive({"method": "initialize", "id": 1})
server.receive({"method": "initialized"})
events = server.receive({"method": "turn/start", "id": 2, "params": {
    "threadId": "a", "input": [{"type": "text", "text": "Try blue."}]
}})
assert events[1]["result"]["turn"]["status"] == "inProgress"
assert server.advance(24) == []
assert server.advance(1)[0]["method"] == "turn/completed"
```

Implement new protocol operations in `Simulator._handle` and queue delayed events through `_after`. The CLI bridges the virtual clock to monotonic time. Run `python3 -B test_simulator.py` or `cargo test -p hoop-integrations` for protocol, fault and transport tests.
