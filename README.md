# Hoop

Hoop is a native canvas for reviewing agent-created designs. Run `cargo run -p hoop` for local work or `cargo run -p hoop -- --demo` for an isolated sample. Set `HOOP_DB` to choose a different database file.

## Connect Codex

The regular desktop app runs a Streamable HTTP MCP worker on `http://127.0.0.1:39741/mcp` for as long as Hoop is open. The demo keeps the server disabled. Start Hoop before starting a Codex session.

For a token-protected setup, use a private shell and start both programs with the same environment. Generate a fresh token each time you restart the pair.

```sh
export HOOP_MCP_TOKEN="$(openssl rand -hex 32)"
cargo run -p hoop &
codex mcp add hoop --url http://127.0.0.1:39741/mcp --bearer-token-env-var HOOP_MCP_TOKEN
codex mcp get hoop
```

The `add` command is a one-time step. The equivalent configuration in `~/.codex/config.toml` is

```toml
[mcp_servers.hoop]
url = "http://127.0.0.1:39741/mcp"
bearer_token_env_var = "HOOP_MCP_TOKEN"
```

If `HOOP_MCP_TOKEN` is unset when launching Hoop, omit the token option in Codex too. In that case any local process can read and modify projects. Use a token on shared machines. Hoop rejects browser origins and other hostnames. Keep the listener private, including when using development port forwarding.

Check `/mcp` in Codex and ask it to list Hoop projects. See [Codex MCP configuration](https://developers.openai.com/codex/mcp/), the [Codex config schema](https://github.com/openai/codex/blob/main/codex-rs/core/config.schema.json) and the [Hoop agent skill](.agents/skills/hoop/SKILL.md).

## Protocol

Send JSON-RPC 2.0 POST requests with `Content-Type: application/json`. Hoop negotiates MCP 2025-03-26, 2025-06-18 or 2025-11-25 and provides a stateless tools capability. It supports `initialize`, `ping`, `tools/list` and `tools/call`. Notifications return HTTP 202. Responses are JSON. Tool results include text and structured data, plus a PNG image block for annotated frames. No upload directory or external storage service is needed.

| Task | Tools |
| --- | --- |
| Discover projects and register the local reviewer | `list_projects`, `create_project`, `register_user`, `set_appearance` |
| Inspect or arrange designs | `list_frames`, `get_frame`, `move_frame`, `set_camera`, `focus_frame`, `set_favorite` |
| Submit one batch and inspect history | `commit_frames`, `list_changes` |
| Review and resolve feedback | `list_comments`, `get_annotated_frame`, `add_comment`, `solve_comment`, `delete_comment` |

The HTTP worker validates rendered content off the UI thread. The desktop applies accepted operations through the same live library and background writer as local edits. Success acknowledges application to the open library. The database writer flushes asynchronously. A request may contain up to 2 MiB of JSON and each commit supports up to 64 edits.

Run `cargo test -p hoop-server` for transport and workflow tests. Run `scripts/check` for workspace checks.

## Review a design

Open a project, then ask the connected agent to create variants with `commit_frames`. [Frame programs](crates/runtime/README.md) are JS or TS function bodies returning SVG. A commit can edit several designs. Each affected frame advances by one iteration. Moving or favoriting a frame leaves that count unchanged.

- Scroll a mouse wheel to zoom around the pointer. Pan with two fingers or by holding Space and dragging. Pinch to zoom.
- Drag a title to move its frame. Orange guides show when edges snap. Click the heart to favorite and the info button to inspect the frame.
- Click the artwork for point feedback or drag a region. Enter sends, Shift+Enter inserts a line break and Escape dismisses the draft.
- Press C to toggle canvas comments and B to toggle the review panel. Click a frame name in Comments or Activity to center it. Hover a pin or comment to resolve, reopen or delete. Deletion is immediate.
- Open settings from the Projects screen or use Command+Comma on macOS. Back returns to the previous screen.
