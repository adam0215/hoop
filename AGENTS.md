# Hoop

Hoop is a visual review workspace where people and AI agents together explore, compare, and refine design ideas. The primary focus is UI design, but the same workflow applies to graphics for screen and print.

## Vocabulary

- **Threads** are conversations with an agent in an external harness (e.g., Codex or Claude Code). One thread can have multiple projects.
- **Projects** have one persistent, infinite **canvas** and an optional link to a thread. Identify a thread by its provider and full external ID. Manual projects start unlinked.
- **Frames** each hold one agent-created design at a specific size and position on the canvas. Their content can be interactive.
- **Components** can be shared across frames. Reviewers can inspect a component and compare its variants in isolation.
- **Comments** anchor feedback to a specific point in a frame and move with it.

## Core principles

- **Agent-first.** Build the UI and the local MCP server on the same underlying operations. Expose every user action through MCP and provide a skill that teaches agents how to combine those operations.
- **Collaborative.** Keep designs and feedback together. Make it easy for people to guide the work and for agents to act on that guidance.
- **Local and performance first.** Store project data locally and cache frequently used content so everyday interactions feel instant and work offline. Design for large projects without requiring loading states for routine actions.
- **Lightweight.** Keep the work visible and surface controls where they are needed. Favor features that help people review and refine designs.

## Architecture

- Keep typed coordinates in `hoop-canvas` and IDs and scene queries in `hoop-domain`. Both must link without `std` or a heap allocator.
- Carry domain IDs, frame iterations and coordinate types through the application. Convert raw numbers at the protocol and storage boundaries.
- Route changes from `hoop-ui` and `hoop-mcp` through `hoop-core` commands. Test both entry points in `crates/ui/tests`.
- Cull via `Scene::visible` before building elements. Reuse cached previews. Keep decoding off the UI thread.
- Define Hoop tokens and Rune Kit components in `hoop-design`. Use Rune live transforms for pan and zoom.
- Keep SQLite in `hoop-storage`. Run database and file operations off the UI thread.
- Never commit a `docs/` directory, at any depth.

## Design guidelines

- Choose a complete text style from `crates/design/src/typography.rs` by role. Keep size, weight, tracking and line height together.
- Use spacing tokens from `crates/design/src/spacing.rs` for gaps and padding. Keep insets tied to a radius in `corners.rs`.
- Use the radii in `crates/design/src/corners.rs`. Keep nested rounded corners concentric. For equal insets on both axes, use `inner radius = max(0, outer radius − inset)`. Measure the inset between the two outer edges, including any border that takes up layout space. A 12 px menu with a 5 px inset needs a 7 px item radius.
- Preserve original provider logo colors. Use the official black or white artwork for monochrome marks. Adjust only opacity to balance visual emphasis.
- Use semantic symbols from `crates/design/src/icons.rs` and `NamedButton::button` for press actions. Give every control a meaningful accessible name. Keep Rune accessibility enabled.

## Running Hoop

- Run `cargo run -p hoop` for local projects or `cargo run -p hoop -- --demo` for isolated sample data.
- Use `cargo run -p hoop -- --demo --scene dark --snap /tmp/hoop.png` for a headless snapshot. Other scenes include `light`, `sort`, `canvas`, `comments` and `settings`.

## Verification

- Enable local hooks once per clone with `git config core.hooksPath .githooks`. Run `scripts/check` locally (Python 3.11+ and stable Rust). Add or update tests when behavior changes.
- The local check includes headless Rune tests, the release culling budget in `crates/core/tests/pan_budget.rs` and a 60 Hz headless pan budget in `crates/ui/tests/gestures/viewport.rs`.
- `scripts/check-ui` uses Clippy to forbid known blocking calls in UI, design, core and MCP libraries. Keep blocking work in workers.
- For visual or interaction changes, try the affected workflow in the running app. Check responsiveness with several frames on the canvas.
- Check new action variants against the MCP catalog in `crates/desktop/src/bridge/tests.rs`. Document each tool in `.agents/skills/hoop/SKILL.md`.
- When changing a shared operation, verify that the UI and MCP produce consistent results. Check that saved changes survive reopening the project.
- Report what you verified, what failed, and what you could not check.
