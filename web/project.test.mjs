import test from 'node:test'
import assert from 'node:assert/strict'
import { project, editInstance } from './project.mjs'
import { check } from './typecheck.mjs'

const entry = 'frames/0.tsx'
const button = 'components/Button.tsx'
const token = 'tokens/color.tsx'
const files = {
  [entry]:
    'import {Button} from "@/components/Button"; export default () => <Button instanceId="order">Order</Button>',
  [button]: `import {component} from "@hoop/sdk"
    import {theme} from "../tokens/color"
    export const Button = component({radius:8, ink:theme.ink}, ({children, radius, ink}) =>
      <button style={{borderRadius:radius, color:ink}}>{children}</button>)`,
  [token]: 'import {tokens} from "@hoop/sdk"; export const theme=tokens({ink:"navy"})',
}

function edit(input, action, values) {
  const result = { ...input, ...editInstance(input, entry, 'order', action, values) }
  check(result)
  return result
}

test('overrides replace local values, reset restores defaults, detach pins a typed closure', () => {
  const graph = check(files)
  assert.deepEqual(graph[token].usages, [button, entry])
  const local = edit(files, 'override', { radius: 3 })
  assert.equal(project(local)[entry].instances[0].overrides, '{{"radius":3}}')
  const changed = edit(local, 'override', { ink: 'red' })
  assert.equal(project(changed)[entry].instances[0].overrides, '{{"ink":"red"}}')
  assert.throws(() => edit(changed, 'override', { radius: 'bad' }), /TS2322/)
  const reset = edit(changed, 'reset')
  assert.equal(reset[entry], files[entry])
  assert.equal(project(reset)[entry].instances[0].overrides, undefined)

  const copy = edit(local, 'detach')
  assert.match(copy[entry], /<Detached_\w+ instanceId="order" overrides=/)
  const detached = project(copy)
  assert.deepEqual(detached[button].usages, [])
  assert.deepEqual(detached[token].usages, [button])
  assert.equal(detached[entry].dependencies.length, 2)
  assert.ok(detached[entry].dependencies.every((p) => p.startsWith('modules/frozen/')))
  delete copy[button]
  delete copy[token]
  edit(copy, 'reset')
})

test('detach preserves used bindings and drops unused originals after the last instance', () => {
  const input = {
    ...files,
    [button]: files[button] + '\nexport default Button; export const unused = 0',
    [entry]: `import Main, {Button as Other, unused} from '@/components/Button'
      export default () => <><Main instanceId={'order'}/><Other instanceId="next" /></>`,
  }
  const first = edit(input, 'detach')
  assert.deepEqual(project(first)[button].usages, [entry])
  assert.match(first[entry], /Button as Other/)
  assert.doesNotMatch(first[entry], /unused|Main/)
  const last = { ...first, ...editInstance(first, entry, 'next', 'detach') }
  assert.deepEqual(check(last)[button].usages, [])
  assert.doesNotMatch(last[entry], /Other/)
})

test('detach respects references to the same binding and refuses shadowed tags', () => {
  const both = { ...files, [entry]: files[entry].replace('Order', '<Button/>') }
  assert.deepEqual(project(edit(both, 'detach'))[button].usages, [entry])
  const shadow = files[entry].replace('() =>', '(Button: React.ElementType) =>')
  assert.throws(
    () => editInstance({ ...files, [entry]: shadow }, entry, 'order', 'detach'),
    /directly imported/,
  )
})

test('detach rewrites asset and inline type dependencies in the frozen copy', () => {
  const input = {
    [entry]: files[entry],
    'assets/logo.png': 'data:image/png;base64,AAAA',
    'modules/props.tsx': 'export type Props = {alt: string}',
    [button]: `import {component} from '@hoop/sdk'
      import url from '@/assets/logo.png'
      type Props = import('../modules/props').Props
      export const Button = component<Props>({alt: 'Logo'}, ({alt}) => <img src={url} alt={alt}/>)`,
  }
  const graph = project(edit(input, 'detach'))
  assert.equal(graph[entry].dependencies.length, 3)
  for (const dep of graph[entry].dependencies) assert.match(dep, /^(assets|modules)\/frozen\//)
})

test('ordinary and SDK exports share the existing declarations list', () => {
  const path = 'modules/library.tsx'
  const source = `import {modes as defineModes} from '@hoop/sdk'
    import * as hoop from '@hoop/sdk'
    const hidden = 1
    export const count = 2, {label} = {label:'Hello'}
    export function title() { return label }
    export type Title = string
    export {hidden as visible}
    export {Button as Buy} from '@/components/Button'
    export * as colors from '../tokens/color'
    export default function App() { return <b/> }
    export const mode = defineModes({day:{ink:'black'}})
    export const Logo = hoop.component({size:1}, ({size}) => <i>{size}</i>)`
  const graph = check({ ...files, [path]: source })
  assert.deepEqual(graph[path].declarations, [
    ...['count', 'label', 'title', 'Title', 'visible', 'Buy', 'colors', 'default'].map((name) => ({
      kind: 'export',
      name,
    })),
    { kind: 'modes', name: 'mode', definition: "{day:{ink:'black'}}" },
    { kind: 'component', name: 'Logo', definition: '{size:1}' },
  ])
})

test('unresolved imports, traversal, cycles and invalid TSX are rejected', () => {
  for (const code of [
    'import "./0"',
    'import "node:fs"',
    'import "../../../private"',
    'export const t=<Header>',
  ])
    assert.throws(() => project({ [entry]: code }))
})

test('manifest paths reject empty and dot segments before publication', () => {
  const asset = 'data:image/png;base64,AAAA'
  for (const name of [
    'assets/logo/',
    'assets//icon.png',
    'assets/.',
    'assets/../icon.png',
    'assets/./icon.png',
    'assets/dir/..',
    'assets/dir\\logo',
    'assets/a:b',
    'assets/a\0b',
    'legacy/logo.png',
    'modules/./item.tsx',
    'tokens//color.tsx',
    '/assets/icon.png',
  ]) {
    assert.throws(() => project({ [name]: asset }), /Invalid file/, name)
  }
  assert.doesNotThrow(() => project({ 'assets/logo..v2.png': asset }))
})

test('detaching identical modules isolates each instance, frame and restored snapshot', () => {
  const other = 'frames/1.tsx'
  const source = files[entry].replace('Order', '<Button instanceId="next"/>')
  const original = { ...files, [entry]: source }
  const first = editInstance(original, entry, 'order', 'detach')
  const fork = project({ ...original, ...first })[entry].imports.find((p) => p !== button)
  const customized = { ...original, ...first, [fork]: first[fork].replace('radius:8', 'radius:20') }
  const next = editInstance(customized, entry, 'next', 'detach')
  const merged = { ...customized, ...next }
  const graph = check(merged)
  assert.match(merged[fork], /radius:20/)
  assert.equal(graph[entry].dependencies.length, 4)
  assert.deepEqual(graph[button].usages, [])

  // The worker can see only the saved dependencies of the frame being edited.
  const separate = editInstance({ ...files, [other]: source }, other, 'order', 'detach')
  const restored = editInstance(original, entry, 'order', 'detach')
  const paths = [first, next, separate, restored].flatMap((changes) =>
    Object.keys(changes).filter((name) => !name.startsWith('frames/')),
  )
  assert.equal(new Set(paths).size, 8)
})
