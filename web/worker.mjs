// Line-delimited local worker. Project code runs only in an opaque Chromium
// document. Never hand a project import to Node or a disk-based resolver.
import { build } from 'esbuild'
import { compile } from 'tailwindcss'
import { chromium } from 'playwright-core'
import { createHash } from 'node:crypto'
import { readFileSync, existsSync } from 'node:fs'
import { createInterface } from 'node:readline'
import { createRequire } from 'node:module'
import { tmpdir } from 'node:os'
import { resolve } from './resolve.mjs'
const require = createRequire(import.meta.url)
const sdk = readFileSync(new URL('./sdk.tsx', import.meta.url), 'utf8')
const sheet = readFileSync(require.resolve('tailwindcss/index.css'), 'utf8')
const cache = new Map(),
  views = new Map()
const hash = (text) => createHash('sha256').update(text).digest('hex')
const rules =
  "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data:; font-src data:; media-src data:; base-uri 'none'; frame-ancestors 'none'; form-action 'none'; sandbox allow-scripts"
const previews = []
let browser
async function start() {
  const local = [
    '/usr/bin/chromium',
    '/usr/bin/google-chrome',
    '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome',
  ].find(existsSync)
  const executablePath = process.env.HOOP_CHROMIUM || local
  const instance = await chromium.launch({
    executablePath,
    chromiumSandbox: process.env.HOOP_TRUSTED_TEST_FIXTURES !== '1',
    env: { HOME: tmpdir(), PATH: process.env.PATH, LANG: 'en_US.UTF-8' },
    args: [
      '--disable-background-networking',
      '--disable-extensions',
      '--disable-sync',
      '--disable-features=WebRtcAllowInputVolumeAdjustment',
      '--force-webrtc-ip-handling-policy=disable_non_proxied_udp',
    ],
  })
  instance.on('disconnected', () => {
    views.clear()
    previews.length = 0
    browser = null
  })
  return instance
}
const es = { jsx: 'automatic', target: 'chrome120', logLevel: 'silent' }
// Bundle React once per worker. Only these trusted imports touch node_modules.
let vendor
const libraries = ['react', 'react/jsx-runtime', 'react-dom', 'react-dom/client']
async function reactRuntime() {
  const contents = libraries
    .map((name) => 'globalThis[' + JSON.stringify(name) + ']=require(' + JSON.stringify(name) + ');')
    .join('')
  const result = await build({
    ...es,
    stdin: { contents, resolveDir: import.meta.dirname },
    platform: 'browser',
    bundle: true,
    write: false,
    minify: true,
  })
  return result.outputFiles[0].text.replace(/<\/script/gi, '<\\/script')
}
async function bundle(files, entry) {
  const imports = new Set()
  const key = hash(JSON.stringify([entry, files]))
  if (cache.has(key)) return cache.get(key)
  const result = await build({
    ...es,
    stdin: {
      contents:
        'import React from "react";import {createRoot} from "react-dom/client";import {flushSync} from "react-dom";import App from "@/' +
        entry +
        '";' +
        'const root=createRoot(document.getElementById("hoop"),{onUncaughtError:e=>{window.__failure=String(e)}});flushSync(()=>root.render(<App />));window.__ready=true;',
      loader: 'tsx',
      resolveDir: import.meta.dirname,
    },
    bundle: true,
    write: false,
    minify: true,
    platform: 'browser',
    format: 'iife',
    plugins: [
      {
        name: 'project',
        setup(plugin) {
          plugin.onResolve({ filter: /.*/ }, (args) => {
            if (
              ['react', 'react/jsx-runtime'].includes(args.path) ||
              (libraries.includes(args.path) && args.importer === '<stdin>')
            )
              return { path: args.path, namespace: 'vendor' }
            if (args.path === '@hoop/sdk') return { path: args.path, namespace: 'sdk' }
            return { path: resolve(files, args.importer, args.path), namespace: 'blob' }
          })
          plugin.onLoad({ filter: /.*/, namespace: 'vendor' }, ({ path }) => ({
            contents: 'module.exports=globalThis[' + JSON.stringify(path) + ']',
          }))
          plugin.onLoad({ filter: /.*/, namespace: 'sdk' }, () => ({ contents: sdk, loader: 'tsx' }))
          plugin.onLoad({ filter: /.*/, namespace: 'blob' }, ({ path }) => {
            imports.add(path)
            return { contents: files[path], loader: path.startsWith('assets/') ? 'text' : 'tsx' }
          })
        },
      },
    ],
  })
  const tailwind = await compile(sheet)
  const candidates = new Set()
  for (const p of imports)
    if (p.endsWith('.tsx')) {
      for (const word of files[p].split(/[\s"'`<>={}]+/)) if (word.length < 256) candidates.add(word)
    }
  const css = tailwind.build([...candidates]).replace(/<\/style/gi, '<\\/style')
  const prefix =
    '<!doctype html><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><style>' +
    css +
    '\nhtml,body,#hoop{min-height:100%}html{background:white}</style><div id="hoop"></div><script>'
  const suffix = result.outputFiles[0].text.replace(/<\/script/gi, '<\\/script') + '</script>'
  const compiled = { key, prefix, suffix }
  if (cache.size >= 20) cache.delete(cache.keys().next().value)
  cache.set(key, compiled)
  return compiled
}

async function mounted(frame, view) {
  const status = await frame.evaluate(async () => {
    await document.fonts.ready
    return { ready: window.__ready, error: window.__failure }
  })
  if (view.error || !status.ready || status.error)
    throw Error(view.error || status.error || 'Frame did not mount')
}

async function newView(compiled, width, height) {
  browser ??= start().catch((error) => {
    browser = null
    throw error
  })
  vendor ??= reactRuntime().catch((error) => {
    vendor = null
    throw error
  })
  const [instance, runtime] = await Promise.all([browser, vendor])
  const context = await instance.newContext({
    viewport: { width, height },
    acceptDownloads: false,
    offline: true,
  })
  const html = compiled ? compiled.prefix + runtime + compiled.suffix : shell(runtime)
  const page = await context.newPage()
  let initial = true
  await context.route('**/*', (route) => {
    if (initial && route.request().url() === 'https://hoop.invalid/') {
      initial = false
      return route.fulfill({
        body: html,
        headers: { 'Content-Security-Policy': rules, 'Content-Type': 'text/html; charset=utf-8' },
      })
    }
    return route.abort()
  })
  await context.routeWebSocket('**/*', (socket) => socket.close())
  const view = { context, page }
  page.on('pageerror', (e) => {
    view.error = e.message
  })
  try {
    await page.goto('https://hoop.invalid/', { waitUntil: 'load', timeout: 4500 })
    if (compiled) await mounted(page, view)
    view.client = await context.newCDPSession(page)
    return view
  } catch (e) {
    await context.close()
    throw e
  }
}

// Only static desktop previews share a page, scoped to a single project.
// The parent never runs project code. Each srcdoc inherits the full response
// CSP and has a fresh opaque origin; remove it before accepting another job.
// Keep the trusted React bundle as inert text in the head to avoid shipping
// it across the browser connection for every thumbnail.
function shell(runtime) {
  return '<!doctype html><style>body{margin:0;overflow:hidden}iframe{display:block;border:0}</style>' +
    '<script type="text/plain" id="runtime">' + runtime + '</script><body>'
}

async function previewPage(project, width, height, lane) {
  const preview = previews[lane]
  if (preview?.project === project) return preview
  if (preview) {
    previews[lane] = null
    await preview.context.close()
  }
  const view = await newView(null, width, height)
  view.project = project
  previews[lane] = view
  return view
}

async function thumbnail({ files, entry, width, height, target, previewProject, session }, lane = 0) {
  if (session || typeof previewProject !== 'string') throw Error('Expected static desktop preview')
  // Always join both operations before processing another request, including
  // when esbuild rejects input while the browser is still starting.
  const [page, compiled] = await Promise.allSettled([
    previewPage(previewProject, width, height, lane),
    bundle(files, entry),
  ])
  if (page.status === 'rejected') throw page.reason
  if (compiled.status === 'rejected') throw compiled.reason
  const view = page.value
  // A hung document must not take its neighbors down with the worker.
  // Start the deadline only after browser launch and compilation.
  let timer
  try {
    return await Promise.race([
      paintThumbnail(view, compiled.value, width, height, target),
      new Promise((_, reject) => {
        timer = setTimeout(() => reject(Error('Preview timed out')), 3000)
      }),
    ])
  } catch (error) {
    previews[lane] = null
    // A stuck renderer can also delay close. It no longer owns this lane.
    void view.context.close().catch(() => {})
    throw error
  } finally {
    clearTimeout(timer)
  }
}

async function paintThumbnail(view, compiled, width, height, target) {
  const size = view.page.viewportSize()
  const resized = size.width !== width || size.height !== height
  if (resized) await view.page.setViewportSize({ width, height })
  view.error = undefined
  await view.page.evaluate(
    ({ prefix, suffix, width, height, target }) =>
      new Promise((resolve) => {
        const frame = document.createElement('iframe')
        frame.setAttribute('sandbox', 'allow-scripts')
        frame.width = width
        frame.height = height
        const x = target[0] / width
        const y = target[1] / height
        // A rounded raster can have a slightly different aspect ratio.
        // Fit both edges inside the capture without changing layout.
        if (x !== y) {
          const scale = Math.max(x, y)
          frame.style.transformOrigin = '0 0'
          frame.style.transform = `scale(${x / scale}, ${y / scale})`
        }
        frame.onload = () => resolve()
        frame.srcdoc = prefix + document.getElementById('runtime').textContent + suffix
        document.body.replaceChildren(frame)
      }),
    { ...compiled, width, height, target },
  )
  await mounted(view.page.mainFrame().childFrames()[0], view)
  // The iframe can mount before Chrome paints the resized parent surface.
  // Allow one paint between callbacks only when reusing a different size.
  if (resized) {
    await view.page.evaluate(() =>
      new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve))),
    )
  }
  const data = await capture(view.client, width, height, target)
  await view.page.evaluate(() => document.body.replaceChildren())
  return data
}

async function capture(client, width, height, [w, h], viewport = false) {
  // Width and height are rounded independently when downsampling. Using
  // width alone for a 390x844 design would give 98x212 instead of 98x211.
  const scale = Math.max(w / width, h / height)
  const options = {
    format: 'png',
    optimizeForSpeed: true,
    fromSurface: true,
    // On resize the native Chrome surface may be shorter than the page.
    // Capture the entire requested rectangle instead of padding it white.
    captureBeyondViewport: !viewport,
    clip:
      viewport && w === width && h === height
        ? undefined
        : { x: 0, y: 0, width: w / scale, height: h / scale, scale },
  }
  try {
    return (await client.send('Page.captureScreenshot', options)).data
  } catch (error) {
    // A cold Chrome surface occasionally misses its first compositor frame.
    if (viewport || !error.message.includes('Unable to capture screenshot')) throw error
    return (await client.send('Page.captureScreenshot', options)).data
  }
}

async function render({ files, entry, width, height, target, session, event, changesOnly }) {
  const id = session || 'static'
  let view = views.get(id)
  const compiled = files && (await bundle(files, entry))
  if (!compiled && !view) throw Error('Preview session ended')
  const signature = compiled ? compiled.key + '-' + width + '-' + height : view.signature
  if (view && (view.signature !== signature || !session)) {
    await view.context.close()
    views.delete(id)
    view = null
  }
  if (!view) {
    if (views.size >= 5) {
      const oldest = views.keys().next().value
      await views.get(oldest).context.close()
      views.delete(oldest)
    }
    view = { ...(await newView(compiled, width, height)), signature }
    views.set(id, view)
  }
  const { page, client } = view
  for (const input of Array.isArray(event) ? event : event ? [event] : []) {
    const { type, x, y, dx, dy, key, text } = input
    if (type === 'down' || type === 'up') {
      await page.mouse.move(x, y)
      await page.mouse[type]()
    }
    if (type === 'click') await page.mouse.click(x, y)
    if (type === 'hover') await page.mouse.move(x, y)
    if (type === 'scroll') {
      await page.mouse.move(x, y)
      await page.mouse.wheel(dx, dy)
    }
    if (type === 'key') await page.keyboard.press(key)
    if (type === 'text') await page.keyboard.insertText(text)
  }
  if (event?.type === 'scroll' || (Array.isArray(event) && event.some((e) => e.type === 'scroll')))
    await page.evaluate(
      () => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r()))),
    )
  const data = await capture(client, width, height, target, true)
  if (!session) {
    views.delete(id)
    await view.context.close()
  }
  if (changesOnly) {
    if (view.previous === data) return null
    view.previous = data
  }
  return data
}

async function handle(request) {
  const { op, files, entry, id, action, values } = request
  if (op === 'edit') return (await import('./project.mjs')).editInstance(files, entry, id, action, values)
  if (op === 'inspect')
    return request.validate
      ? (await import('./typecheck.mjs')).check(files)
      : (await import('./project.mjs')).project(files)
  if (op === 'close') {
    const view = views.get(request.session)
    views.delete(request.session)
    await view?.context.close()
    return true
  }
  if (op === 'thumbnails') {
    const { items } = request
    if (!Array.isArray(items) || items.length < 1 || items.length > 4)
      throw Error('Expected 1–4 desktop previews')
    return Promise.all(
      items.map(async (item, lane) => {
        try {
          return { data: await thumbnail(item, lane) }
        } catch (e) {
          return { error: e.message.slice(0, 2000) }
        }
      }),
    )
  }
  if (!request.session && typeof request.previewProject === 'string') return thumbnail(request)
  return render(request)
}
const lines = createInterface({ input: process.stdin, crlfDelay: Infinity })
// The desktop can quit while a preview is rendering. Finish through the
// normal shutdown path so Playwright can close Chromium and its profile.
process.stdout.on('error', (error) => {
  if (error.code !== 'EPIPE') throw error
  lines.close()
  process.stdin.destroy()
})
for await (const line of lines) {
  if (process.stdout.destroyed) break
  const timeout = setTimeout(async () => {
    setTimeout(() => process.exit(124), 1000)
    try {
      await (await browser)?.close()
    } finally {
      process.exit(124)
    }
  }, 12000)
  try {
    const data = await handle(JSON.parse(line))
    process.stdout.write(JSON.stringify({ data }) + '\n')
  } catch (e) {
    process.stdout.write(JSON.stringify({ error: e.message.slice(0, 2000) }) + '\n')
  } finally {
    clearTimeout(timeout)
  }
}
await (await browser)?.close()
