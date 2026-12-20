# Hoop

Hoop is a desktop app for iterating on designs together with an agent. Compare drafts side by side and pin comments where you want changes. The agent can revise each draft in place.

![Three Forma covers side by side with review comments](.github/hoop.png)

## Try the demo

The demo requires stable Rust and runs without an agent.

```sh
cargo run -p hoop -- --demo
```

Open **Forma — Identity system**. Click a cover or drag over an area to comment. Changes disappear when you quit the demo.

## Third-party harnesses

Right now only Codex but Claude Code and more coming soon.

### Connect Codex

Register Hoop’s local MCP server once with the Codex CLI.

```sh
codex mcp add hoop --url http://127.0.0.1:39741/mcp --bearer-token-env-var HOOP_MCP_TOKEN
```

Start Hoop and Codex in the same shell so they share a token.

```sh
export HOOP_MCP_TOKEN="$(openssl rand -hex 32)"
cargo run -p hoop &
```

Once Hoop opens, run `codex` and try this prompt.

> Create two mobile checkout screens side by side in Hoop. Show the order summary expanded in one and collapsed in the other.

Link the thread using the chain icon beside the project name. Click **Ask Codex to fix** to have Codex address unresolved comments.

Hoop saves projects locally. Without `HOOP_MCP_TOKEN`, any local process can read and edit them through MCP.
