# React frame runtime

Run `npm ci --prefix web` with Node 22+ (include development dependencies for the React types). Install Chromium with `npm run browser --prefix web` or point `HOOP_CHROMIUM` at a local Chrome executable. For a relocated installation set `HOOP_WEB_DIR` to the directory containing worker.mjs and its dependencies.

Project files live in a virtual directory. Each frames/{number}.tsx exports a React component. Use static relative imports or @/ paths to components/, tokens/, modules/ and assets/. The [agent guide](../../.agents/skills/hoop/SKILL.md) contains a complete MCP batch. The [SDK](../../web/sdk.tsx) defines typed tokens, mode maps, asset and frame helpers, and components with main defaults, props and local overrides in that order. Modes are project-defined values. Select them with ordinary React state, CSS or media queries.

A persistent Node worker validates virtual imports and React TSX, bundles only the reachable graph with esbuild and generates Tailwind 4 styles from literal class names. Keep each TSX file within 64 KiB. Frames have 1–8192 pixels per side and at most 16,777,216 pixels. Cycles, imports from other frames, arbitrary packages, dynamic imports and filesystem imports are unsupported.

Frame code runs in Chromium in a fresh offline browser context with a sandboxed document and a restrictive content security policy. Use local data assets. Static previews share a bounded pixel cache. Play creates a live page on a separate worker, forwards input and streams changed pixels into the native canvas. Stop discards React state. Preview and history pixels are rendered by the browser. The canvas does not embed an OS webview. Browser extensions, OS clipboard integration, IME composition and browser accessibility trees are outside this input bridge.

Production requires the Chromium sandbox. The HOOP_TRUSTED_TEST_FIXTURES switch exists exclusively for controlled fixtures in isolated CI without user namespaces. Never enable it for real projects or a network-facing service.
