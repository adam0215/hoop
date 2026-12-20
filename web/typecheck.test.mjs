import test from 'node:test'
import assert from 'node:assert/strict'
import fs from 'node:fs'
import { check } from './typecheck.mjs'

const entry = 'frames/0.tsx'
const module = 'modules/theme/index.tsx'
const fixture = {
  'DESIGN.md': '# Do not parse as TSX',
  'assets/icon.png': 'data:image/png;base64,AAAA',
  [module]: `import { tokens, modes } from '@hoop/sdk'
    export const theme = modes({ light: tokens({ color: "red", size: 12 }) })`,
  'components/Button.tsx': `import { component } from '@hoop/sdk'
    import { theme } from '../modules/theme'
    export const Button = component({ ...theme.light, disabled: false },
      ({ color, size, disabled, children }) =>
        <button disabled={disabled} style={{color, fontSize: size}}>{children}</button>)`,
  [entry]: `import React, { useState } from 'react'
    import { frame, asset } from '@hoop/sdk'
    import icon from '@/assets/icon.png'
    import { Button } from '@/components/Button.tsx'
    export default frame(function App() {
      const [n, setN] = useState(0)
      const style: React.CSSProperties = { display: 'flex' }
      return <div style={style} onClick={e => setN(n + e.currentTarget.clientWidth)}>
        <img src={asset(icon)}/>
        <Button instanceId="order" disabled={false} overrides={{size: 14, color: 'blue'}}>{n}</Button>
      </div>
    })`,
}

test('React, JSX, SDK, assets, aliases and directory index imports have real types', () => {
  check(fixture)
  for (const [before, after, diagnostic] of [
    ['clientWidth', 'notAProperty', /TS2339.*notAProperty/],
    ["display: 'flex'", 'display: 42', /TS2322/],
    ['asset(icon)', 'asset(icon.toFixed())', /toFixed.*does not exist/],
    ['size: 14', "size: 'bad'", /TS2322/],
    ['size: 14', 'missing: true', /TS2353/],
    ['disabled={false}', 'disabled="no"', /TS2322/],
    ['useState(0)', 'useState(false)', /TS2365/],
    ['instanceId="order"', 'unknown={1}', /TS2322/],
  ]) {
    assert.throws(
      () => check({ ...fixture, [entry]: fixture[entry].replace(before, after) }),
      diagnostic,
      after,
    )
  }
  check(fixture)
})

test('strict checking includes unused modules and contextually typed SDK callbacks', () => {
  const valid = `import {component} from '@hoop/sdk'
    const Chip = component<{tone: "light" | "dark"}>({tone: "dark"}, ({tone}) => <i>{tone}</i>)
    export default () => <Chip overrides={{tone: "light"}}/>`
  check({ [entry]: valid })
  assert.throws(() => check({ [entry]: valid.replace('tone: "light"}}', 'tone: "bad"}}') }), /TS2322/)
  assert.throws(
    () => check({ [entry]: valid.replace('{tone}</i>', '{tone.toFixed()}</i>') }),
    /toFixed.*does not exist/,
  )
  assert.throws(
    () => check({ [module]: 'export const f = v => v' }),
    /modules\/theme\/index.tsx:1:18: TS7006/,
  )
})

test('incremental diagnostics survive rejected edits and follow resolution changes', () => {
  const good = {
    [entry]: `import { label } from '@/modules/theme'
      export default () => <b>{label.toUpperCase()}</b>`,
    [module]: 'export const label = "ok"',
  }
  const bad = { ...good, [module]: 'export const label = 23' }
  check(good)
  for (const files of [bad, bad, { ...bad, 'frames/1.tsx': 'export default () => null' }]) {
    assert.throws(() => check(files), /frames\/0.tsx:2:.*TS2339/)
  }
  check(good)
  assert.throws(() => check({ ...good, 'modules/theme.tsx': bad[module] }), /TS2339/)
  check(good)
  assert.throws(() => check({ [entry]: good[entry] }), /unresolved project import/)
  check(good)
})

test('project-controlled imports and references cannot read or probe the host filesystem', (t) => {
  const access = ['readFileSync', 'statSync', 'existsSync', 'realpathSync', 'readdirSync'].map((name) =>
    t.mock.method(fs, name, () => {
      throw new Error('unexpected filesystem access')
    }),
  )
  check(fixture)
  for (const source of [
    'import "/etc/passwd"',
    'import "../../../web/sdk.tsx"',
    'type Bad = import("/etc/passwd").Secret',
    '/// <reference path="/etc/passwd.ts" />\nexport {}',
    '/// <reference types="../../node_modules/@types/react" />\nexport {}',
    '/** @jsxImportSource /etc */\nexport default () => <div/>',
  ])
    assert.throws(() => check({ [entry]: source }), /unresolved project import|TS\d+/)
  assert.throws(() => check({ '../sdk.tsx': 'export {}' }), /Invalid file/)
  for (const method of access) assert.equal(method.mock.callCount(), 0)
})

test('the example project and documented agent batch pass the same strict checker', () => {
  const demo = (name) =>
    fs.readFileSync(new URL('../crates/desktop/src/demo/' + name + '.tsx', import.meta.url), 'utf8')
  const files = { 'tokens/palette.tsx': demo('palette'), 'components/Action.tsx': demo('button') }
  for (const [index, name] of ['orbit', 'tide', 'fold'].entries()) {
    files['frames/' + index + '.tsx'] = demo('print')
      .replace('EDITION', name)
      .replace('ITERATION', '3')
      .replace('LOCAL', index === 1 ? 'overrides={{radius:6}}' : '')
  }
  check(files)
  const guide = fs.readFileSync(new URL('../.agents/skills/hoop/SKILL.md', import.meta.url), 'utf8')
  const batch = JSON.parse(guide.split('```json\n')[1].split('```')[0])
  check({ ...batch.files, [entry]: batch.edits[0].content })
})
