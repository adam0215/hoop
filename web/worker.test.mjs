import test from 'node:test'
import assert from 'node:assert/strict'
import { spawn } from 'node:child_process'
import { once } from 'node:events'
import { createInterface } from 'node:readline'

test('worker exits cleanly if the desktop closes the reply pipe', async () => {
  const child = spawn(process.execPath, ['worker.mjs'], {
    cwd: import.meta.dirname,
    stdio: ['pipe', 'pipe', 'inherit'],
    timeout: 5000,
  })
  const closed = once(child, 'close')
  child.stdout.destroy()
  child.stdin.write('{"op":"close","session":"gone"}\n')
  const [code, signal] = await closed
  assert.equal(signal, null)
  assert.equal(code, 0)
})

// Exercise the real sandbox and capture path, including repeated use of the
// same worker. Comparing PNG bytes catches missing frames and stale pixels.
test('desktop previews isolate documents and preserve responsive browser pixels', async (t) => {
  const child = spawn(process.execPath, ['worker.mjs'], {
    cwd: import.meta.dirname,
    stdio: ['pipe', 'pipe', 'inherit'],
  })
  t.after(() => child.stdin.end())
  const replies = createInterface({ input: child.stdout })[Symbol.asyncIterator]()
  const entry = 'frames/0.tsx'
  const item = (source, options) => ({
    previewProject: 'a',
    width: 390,
    height: 844,
    target: [390, 844],
    entry,
    files: { [entry]: source },
    ...options,
  })
  async function send(request) {
    child.stdin.write(JSON.stringify(request) + '\n')
    const { data, error } = JSON.parse((await replies.next()).value)
    if (error) throw Error(error)
    return data
  }
  const render = async (source, options) => Buffer.from(await send(item(source, options)), 'base64')
  const batch = (...items) => send({ op: 'thumbnails', items })
  const card = `
    export default function Card() {
      return <main className="bg-blue-600 sm:bg-red-500 h-screen">
        <div style={{width: '80vw', height: '90vh', background: 'orange'}}/>
        {innerWidth} × {innerHeight}
      </main>
    }
  `
  const isolated = `
    if (parent === window || window.origin !== 'null') throw Error('missing sandbox')
    if (parent.length !== 1) throw Error('unexpected sibling')
    for (const read of [() => parent.document, () => localStorage, () => document.cookie]) {
      let blocked = false
      try { read() } catch { blocked = true }
      if (!blocked) throw Error('unexpected access')
    }
    window.name = 'old'
    window.old = true
    window.onbeforeunload = () => 'stay'
    export default () => <div style={{ height: '300vh' }}>Previous</div>
  `
  const wide = { width: 760, height: 320, target: [760, 320] }
  await assert.rejects(batch(), /1–4/)
  await assert.rejects(batch(...Array(5).fill(item(card))), /1–4/)
  const results = await batch(
    item(isolated),
    item(card, wide),
    item(card),
    item(card, { target: [60, 83], width: 480, height: 660 }),
  )
  assert.ok(results.every((result) => result.data))
  const odd = Buffer.from(results[3].data, 'base64')
  assert.deepEqual([odd.readUInt32BE(16), odd.readUInt32BE(20)], [60, 83])
  const clean = await render(card, { previewProject: undefined })
  const next = `if (window.name || window.old) throw Error('leaked state');` + card
  assert.equal(results[2].data, clean.toString('base64'))
  assert.ok(clean.equals(await render(next)))
  const ticket = await render(card, { ...wide, previewProject: undefined })
  assert.equal(results[1].data, ticket.toString('base64'))
  assert.ok(ticket.equals(await render(card, wide)))
  const small = await render(card, { target: [98, 211] })
  assert.deepEqual([small.readUInt32BE(16), small.readUInt32BE(20)], [98, 211])
  const edge = card.replace('h-screen', 'h-screen border-b-4 border-black')
  assert.ok(!small.equals(await render(edge, { target: [98, 211] })))
  assert.ok(clean.equals(await render(card)))
  const mixed = await batch(
    item('throw Error("broken"); export default () => null'),
    item(card),
    item(card, { session: 'live' }),
    item('invalid tsx'),
  )
  assert.match(mixed[0].error, /broken/)
  assert.equal(mixed[1].data, results[2].data)
  assert.match(mixed[2].error, /static desktop/)
  assert.match(mixed[3].error, /Build failed/)
  const stuck = await batch(item('while (true) {} export default () => null'), item(card))
  assert.match(stuck[0].error, /timed out/)
  assert.equal(stuck[1].data, results[2].data)
  const recovered = await batch(item(next), item(next, { previewProject: 'b' }))
  assert.deepEqual(recovered, [results[2], results[2]])
})
