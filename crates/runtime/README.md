# Hoop frame programs

Supply a JavaScript or TypeScript **function body**. The renderer passes
`width` and `height` in frame pixels. Return a self-contained SVG string.

```ts
const paper: string = "#f4ede3";
return `<svg xmlns="http://www.w3.org/2000/svg" width="${width}" height="${height}">
  <rect width="100%" height="100%" fill="${paper}"/>
  <text x="20" y="46" font-family="sans-serif" font-size="24">Review</text>
</svg>`;
```

A blank source creates a white frame. Use a matching SVG viewport for accurate
comment coordinates. Text uses installed fonts. Prefer generic fallbacks, escape
XML text, and keep drawing deterministic. A program runs only on cache misses.
Frames are static previews. There is no DOM, package loader or event loop.

## Embedding

Call `Renderer::default().render(source, width, height)` from a background task.
All clients in the process share a bounded queue and a single rendering thread.
Oxc strips TypeScript syntax without type checking. A fresh QuickJS heap runs
one program and is discarded, including any pending promises. Only a string
crosses back to Rust. The host rasterizes it with resvg. Use `render_at` to rasterize a smaller
preview without changing design coordinates. Identical source, frame size and
raster size share the same reference-counted PNG and straight RGBA pixels.
Resizing can reuse transformed JS. Editing the source bypasses both caches.
The combined LRU keeps at most 128 entries and 96 MiB of payloads. Clients
holding a preview reference can retain its pixels after eviction.

[Bun's AOT compiler](https://bun.com/docs/compiler/aot) produces a native
executable at build time. Its documentation describes the mode as experimental
and says builds do not share a cache. Hoop uses embedded engines so edits can
be rendered locally without installing a compiler or launching native code
from the project.

## Isolation and limits

- Up to 64 KiB of source and 1 MiB of SVG. Frame dimensions are 1–8192 px
  per side, up to 16,777,216 pixels total.
- QuickJS has no host bindings for I/O, process APIs, module loading or network
  access. It has a 16 MiB heap limit, a 512 KiB stack limit and a cooperative
  200 ms execution deadline.
- The SVG parser rejects DTDs and limits document depth and node count.
  Image resolution is disabled, including file paths and data URLs. Filters,
  images, scripts, foreignObject, use, markers and patterns are unsupported.
- Isolation is at the language VM level. The compiler, VM and rasterizer share
  the host process. The JS deadline does not bound parsing or rasterization.
  Treat imported projects as trusted local content. Adversarial workloads
  require a separately sandboxed process and OS resource limits.
