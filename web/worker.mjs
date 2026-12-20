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
let browser
async function start() {
  const local = [
    '/usr/bin/chromium',
    '/usr/bin/google-chrome',
    '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome',
  ].find(existsSync)
  const executablePath = process.env.HOOP_CHROMIUM || local
  browser = await chromium.launch({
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
  browser.on('disconnected', () => {
    views.clear()
    browser = null
  })
}
const es = { jsx: 'automatic', target: 'chrome120', logLevel: 'silent' }
// Bundle React once per worker. Only these trusted imports touch node_modules.
let vendor
const libraries = ['react', 'react/jsx-runtime', 'react-dom', 'react-dom/client']
async function reactRuntime() {
  if (!vendor) {
    const contents = libraries
      .map((name) => 'globalThis[' + JSON.stringify(name) + ']=require(' + JSON.stringify(name) + ');')
      .join('')
    vendor = (
      await build({
        ...es,
        stdin: { contents, resolveDir: import.meta.dirname },
        platform: 'browser',
        bundle: true,
        write: false,
        minify: true,
      })
    ).outputFiles[0].text
  }
  return vendor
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
  const css = tailwind.build([...candidates]).replaceAll('</style', '<\\/style')
  const js = ((await reactRuntime()) + result.outputFiles[0].text).replace(/<\/script/gi, '<\\/script')
  const html =
    '<!doctype html><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><style>' +
    css +
    '\nhtml,body,#hoop{min-height:100%}html{background:white}</style><div id="hoop"></div><script>' +
    js +
    '</script>'
  if (cache.size >= 20) cache.delete(cache.keys().next().value)
  cache.set(key, { key, html })
  return { key, html }
}

async function newView(html, width, height) {
  if (!browser) await start()
  const context = await browser.newContext({
    viewport: { width, height },
    acceptDownloads: false,
    offline: true,
  })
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
  let error
  page.on('pageerror', (e) => {
    error = e.message
  })
  try {
    await page.goto('https://hoop.invalid/', { waitUntil: 'load', timeout: 4500 })
    const status = await page.evaluate(async () => {
      await document.fonts.ready
      return { ready: window.__ready, error: window.__failure }
    })
    if (error || !status.ready || status.error)
      throw Error(error || status.error || 'Frame did not mount')
    const client = await context.newCDPSession(page)
    return { context, page, client }
  } catch (e) {
    await context.close()
    throw e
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
    view = { ...(await newView(compiled.html, width, height)), signature }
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
  const result = await client.send('Page.captureScreenshot', {
    format: 'png',
    optimizeForSpeed: true,
    fromSurface: true,
    clip: target[0] === width ? undefined : { x: 0, y: 0, width, height, scale: target[0] / width },
  })
  if (!session) {
    views.delete(id)
    await view.context.close()
  }
  if (changesOnly) {
    if (view.previous === result.data) return null
    view.previous = result.data
  }
  return result.data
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
  return render(request)
}
const lines = createInterface({ input: process.stdin, crlfDelay: Infinity })
for await (const line of lines) {
  const timeout = setTimeout(() => process.exit(124), 12000)
  try {
    const data = await handle(JSON.parse(line))
    process.stdout.write(JSON.stringify({ data }) + '\n')
  } catch (e) {
    process.stdout.write(JSON.stringify({ error: e.message.slice(0, 2000) }) + '\n')
  } finally {
    clearTimeout(timeout)
  }
}
await browser?.close()
