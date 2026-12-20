# Hoop

Hoop is a native canvas for reviewing agent-created designs. Run `cargo run -p hoop` for local work or `cargo run -p hoop -- --demo` for an isolated sample. Set `HOOP_DB` to choose a different database file.

Install Node 22+ and run `npm ci --prefix web` once. Hoop uses local Chrome or Chromium. To install a dedicated browser, run `npm run browser --prefix web`. Override the executable with `HOOP_CHROMIUM`. The worker starts on demand. See the [runtime and project SDK](crates/runtime/README.md).

Keep the adjacent `.blobs` directory with the database when moving or backing up Hoop. Close the app first. SQLite indexes the local content-addressed files and their version manifests. Legacy frame programs are archived for manual conversion to React.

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

## Link a project to a conversation

A project has one optional `thread`. A linked project stores the provider and the full, case-sensitive conversation ID assigned by that provider. Multiple projects can share the same conversation. Use `create_project` to link a new project and open it in the active tab in one call.

```json
{
  "name": "Posters",
  "thread": {"provider": "codex", "threadId": "0192a679-b22c-7ca5-8bac-76349752d008"},
  "open_in_new_tab": false
}
```

For Codex, use the current conversation’s `CODEX_THREAD_ID` or the full ID from the desktop picker. The supported provider keys are `codex`, `claude_code`, `opencode`, `pi`, `amp` and `antigravity`. The ID must be a nonempty string of up to 256 bytes without whitespace or control characters. Hoop stores links for all six providers. Only Codex supports live thread lookup and review requests.

Run `set_thread` with `project` and `thread` to change the link on an existing project. Pass `{"project": 1, "thread": null}` to disconnect it. A null `threadId` also clears the whole link. New manual projects and calls to `create_project` that omit `thread` start unlinked. Both tools and `list_projects` return the same object or `null`. Numeric thread IDs are no longer accepted.

## Ask Codex to fix unresolved comments

With the Codex CLI on PATH or bundled in ChatGPT for Mac, select the chain icon beside a project title and choose one of the ten most recent threads. The menu shows five threads first. Choose **View more** to see up to five more. Hover over the chain icon to see its cached title. When linked, the menu shows the current thread. Use the red unlink button before choosing a different thread. Choosing a thread or changing its link through MCP never sends a message. Sending a review request requires a click in Hoop.

**Ask Codex to fix** appears for a verified idle thread when Hoop’s MCP listener is running. It asks Codex to fix unresolved comments in this project and mark verified fixes solved. The agent still needs Hoop configured in Codex to read the comments and their annotated frames. **Request sent** means Codex accepted the turn. **Queued** means the Codex session that already has the thread open can pick up the request. Click **Not sent** to see a rejection and dismiss it. If delivery is uncertain, Hoop keeps a warning on the project for this session. Check Codex and acknowledge the warning in the thread menu before sending another request. Keep Hoop open during the review. See the [local integration](crates/integrations/README.md) for transport requirements and limitations.

## Simulate a review

Use a source checkout with Python 3 and a free local MCP port. Run this command from the repository root.

```sh
HOOP_SIM_SCENARIO="$PWD/crates/integrations/simulator/scenarios/review.json" \
  cargo run -p hoop -- --simulate-codex
```

This starts an empty, in-memory Hoop workspace with the real local MCP endpoint. Closing the window discards its projects. The integration launches only the bundled simulator, even if it disconnects. Choose a sample thread and press **Ask Codex to fix**. The simulator accepts messages and advances turn state. A separate scripted agent can watch the optional `HOOP_SIM_LOG` trace and act through MCP. See the [simulator guide](crates/integrations/simulator/README.md) for scenarios, timing, event logs and failure injection. Use synthetic data for traces. Run `cargo test -p hoop-integrations` to exercise the protocol.

## Protocol

Send JSON-RPC 2.0 POST requests with `Content-Type: application/json`. Hoop negotiates MCP 2025-03-26, 2025-06-18 or 2025-11-25 and provides a stateless tools capability. It supports `initialize`, `ping`, `tools/list` and `tools/call`. Notifications return HTTP 202. Responses are JSON. Tool results include text and structured data, plus a PNG image block for annotated frames. No upload directory or external storage service is needed.

| Task | Tools |
| --- | --- |
| Manage window tabs | `list_tabs`, `open_tab`, `select_tab`, `close_tab`, `move_tab`, `reorder_tabs` |
| Discover projects and register the local reviewer | `list_projects`, `create_project`, `open_project`, `set_thread`, `register_user`, `set_appearance` |
| Inspect or arrange designs | `list_frames`, `get_frame`, `move_frame`, `set_camera`, `focus_frame`, `clear_selection`, `set_favorite` |
| Submit one batch and inspect history | `commit_frames`, `list_changes` |
| Review and resolve feedback | `list_comments`, `get_annotated_frame`, `add_comment`, `solve_comment`, `delete_comment` |

The canvas hides solved comments. `get_annotated_frame` includes them so the numbered annotations still match the comment history.

The HTTP worker validates rendered content off the UI thread. The desktop applies accepted operations through the same live library and background writer as local edits. Success acknowledges application to the open library. The database writer flushes asynchronously. Only one Hoop instance can own a database at a time. If a save fails, Hoop shows a persistent warning and blocks further MCP changes. Read-only queries still return the live snapshot with `saving_failed: true` so you can copy unsaved work before closing. A request may contain up to 2 MiB of JSON and each commit supports up to 64 edits and 256 shared files. The active project supports 1,024 shared paths and 16 MiB of current source and assets. Encoded assets are limited to 1 MiB each and 8 MiB together.

Run `cargo test -p hoop-server` for transport and workflow tests. Run `scripts/check` for workspace checks.

## Review a design

The grid button opens Projects and keeps your tabs open. Use **+** to open a blank tab. To create a project, click the plus beside Settings, type a name and press Enter or click the checkmark. Escape cancels. Drag a tab to reorder it, hover to close it or choose a hidden tab from **+N** to swap it into the last visible slot. Hoop saves open tabs, their order and the active tab in the local database. On restart only the active project loads previews initially. Closing the last one returns to Projects. Each tab saves its own pan and zoom. A new view starts at the last camera position set in the project. Tabs share selection and edits. The desktop builds one canvas and retains decoded previews for up to three recently used projects within a shared 128 MiB budget. Hovering over a sleeping tab requests up to four previews from its viewport.

Projects has the reserved ID 0 in `active_tab` and `select_tab`. It stays outside the ordered list. Both `open_project` and `create_project` accept `open_in_new_tab` (true for a new tab, false to replace the active tab) or `replace_tab` (a specific ID from `list_tabs`). With no options, creation leaves navigation unchanged and opening prefers an existing tab, then replaces the active tab.

A connected agent can start with `create_project` and use the returned project ID in `commit_frames` to add variants. The new project appears immediately in Projects. The agent can call `open_project` with that ID before or after creating variants. Hoop confirms the project name and ID once it is open and keeps its camera and panel selection. Select the chain icon to link a conversation for future reviews. You can also ask the agent to add variants to an existing project. [Frame programs](crates/runtime/README.md) are React TSX modules with a default export. Use `get_project_context` and `get_dependencies` to discover project conventions, then `preview_changes` and `commit_changes` for batches of shared files and frames. A commit can edit several designs. Each affected frame advances by one iteration. Moving or favoriting a frame leaves that count unchanged.

- Scroll a mouse wheel to zoom around the pointer. Pan with two fingers or by holding Space and dragging. Pinch to zoom.
- Use the frame menu to play a design, review versions or delete it. While playing, click, type or scroll in the live page. Escape ends playback. Agents can use `set_playing_frame` with a frame ID or null. Tab toggles canvas controls. Width presets switch the CSS viewport and shift adjacent frames.
- In version history, hover a row to preview its saved design. Restore makes a new revision. Duplicate places a separate frame in the next free space to the right. Each comment records the version it was made on.
- Follow agent tracks the current working frame. Jump to latest focuses the last edit on demand. Working indicators expire after two minutes without renewal.
- Drag a title to move its frame. Click empty canvas to clear the selection. Orange guides show matching edges and equal gaps between frames. Use the arrow keys to move a selected frame by one canvas pixel, or hold Shift to move by eight. Exact matches show the same guides briefly. Click the heart to favorite and the info button to inspect the frame.
- Click the artwork for point feedback or drag a region. Enter sends, Shift+Enter inserts a line break and Escape dismisses the draft.
- Press C to toggle canvas comments and B to toggle Comments. Opening Activity replaces Comments and vice versa. Close the active panel to use the full canvas. Click a frame name in Comments or Activity to center it. Hover a pin or comment to resolve or delete. Solved comments only appear in the panel, where you can reopen them. Deletion is immediate.
- Open settings from the Projects screen or use Command+Comma on macOS. Back returns to the previous screen.

## Measure desktop startup

Build with `cargo build --locked --release -p hoop`. Run
`HOOP_STARTUP_TRACE=1 target/release/hoop` and quit normally to print
Rune's launch milestones in milliseconds from entry to `main`. On macOS,
use `frame.first.on_display` when Metal supplies it. The CPU path records
`frame.first.cpu`. Check `window.shown` as well. The `Hoop startup` lines exclude OS work before `main`. When the OS supplies a process start time, the `Hoop process` lines include it. Use Instruments' App Launch template on the signed
Mac app to include process creation and dynamic linking.

Compare fresh processes with the same window size and database. Record the
first run separately from the median of repeated launches. Use a disposable
`HOOP_DB` for first-run measurements. Normal launches restore the project
index, tab order, active project and camera together. The storage worker
then loads frames, comments and revisions from the same SQLite snapshot.
You can switch tabs or pan while it works. Installing the canvases preserves
the latest navigation. MCP requests wait for the full snapshot. Scene and
snapshot arguments load the full state before applying scripted actions.

Check three startup cases separately: a new database, Projects with saved
projects, and a saved canvas with several tabs. Compare like-for-like data
using disposable copies. The first open upgrades older databases to schema
version 4. Each existing tab inherits its project’s saved camera. External IDs survive the upgrade.
Keep a backup for use with older builds.

For foreground launches of a bundled macOS app, Hoop requests interactive
scheduling before starting Metal and storage. Rune can prefetch executable
pages on cold starts. It keeps a list of page ranges in
`Hoop/launch-pages.bin` under the OS cache directory. Set
`RUNE_IMAGE_PAGES=off` to disable both recording and prefetching.

On macOS, the storage worker loads the active canvas first. Up to four
frames with the largest visible area at the saved camera start loading
while the window opens. For normal file-backed launches, Hoop keeps up to
32 MiB of preview pixels in `~/Library/Caches/Hoop/preview-cache.sqlite`.
The cache is disposable. Each hit is provisional until the shared renderer
checks the frame again after launch, including any changes to system fonts.
Memory databases, demo mode and scripted launches skip the disk cache.

On Linux/X11, Hoop creates Xlib's standard private `~/.compose-cache`
directory if absent. Xlib can then reuse its compiled keyboard composition
table across launches and other X11 apps. A custom `XCOMPOSECACHE` or
`XCOMPOSEFILE` takes precedence. Hoop does not modify existing permissions.
On Linux, MCP and preview workers start after Rune submits the first native frame.

On Linux, Hoop skips Vulkan discovery when no known GPU device is present
and no adapter, driver or rendering mode is configured. Set
`RUNE_CPU_FIRST=auto` to request Rune's usual device discovery, for example
when using a GPU with a nonstandard device path.
