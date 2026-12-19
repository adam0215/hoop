# Hoop

Hoop is a visual review workspace where people and AI agents together explore, compare, and refine design ideas. The primary focus is UI design, but the same workflow applies to graphics for screen and print.

## Vocabulary

- **Threads** are conversations with an agent in an external harness (e.g., Codex or Claude Code). One thread can have multiple projects.
- **Projects** each belong to one thread and have one persistent, infinite **canvas**.
- **Frames** each hold one agent-created design at a specific size and position on the canvas. Their content can be interactive.
- **Components** can be shared across frames. Reviewers can inspect a component and compare its variants in isolation.
- **Annotations** anchor feedback to a specific point in a frame and move with it.

## Core principles

- **Agent-first.** Build the UI and the local MCP server on the same underlying operations. Expose every user action through MCP and provide a skill that teaches agents how to combine those operations.
- **Collaborative.** Keep designs and feedback together. Make it easy for people to guide the work and for agents to act on that guidance.
- **Local and performance first.** Store project data locally and cache frequently used content so everyday interactions feel instant and work offline. Design for large projects without requiring loading states for routine actions.
- **Lightweight.** Keep the work visible and surface controls where they are needed. Favor features that help people review and refine designs.

## Verification

- Run the relevant checks available in the repository. Add or update tests when behavior changes.
- For visual or interaction changes, try the affected workflow in the running app. Check responsiveness with several frames on the canvas.
- When changing a shared operation, verify that the UI and MCP produce consistent results. Check that saved changes survive reopening the project.
- Report what you verified, what failed, and what you could not check.
