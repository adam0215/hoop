import test from 'node:test'
import assert from 'node:assert/strict'
import {project, editInstance} from './project.mjs'
const entry='frames/0.tsx'
const files={
  [entry]:'import {Button} from "@/components/Button"; export default () => <Button instanceId="order">Order</Button>',
  'components/Button.tsx':'import {component} from "@hoop/sdk";import {theme} from "../tokens/color"; export const Button=component({radius:8,ink:theme.ink},({children,radius,ink})=><button style={{borderRadius:radius,color:ink}}>{children}</button>)',
  'tokens/color.tsx':'import {tokens} from "@hoop/sdk"; export const theme=tokens({ink:"navy"})'
}
test('transitive usages and instance overrides',()=>{
  const graph=project(files)
  assert.deepEqual(graph['tokens/color.tsx'].usages,['components/Button.tsx',entry])
  const local={...files,...editInstance(files,entry,'order','override',{radius:3})}
  assert.equal(project(local)[entry].instances[0].overrides,'{{"radius":3}}')
  const reset=editInstance(local,entry,'order','reset')
  assert.equal(project({...files,...reset})[entry].instances[0].overrides,undefined)
  const copy=editInstance(local,entry,'order','detach')
  assert.match(copy[entry],/<Detached_\w+ instanceId="order" overrides=/)
  assert.ok(Object.keys(copy).some(p=>p.endsWith('/tokens/color.tsx')))
})
test('unresolved imports, traversal, cycles and invalid TSX are rejected',()=>{
  for(const code of ['import "./0"','import "node:fs"','import "../../../private"','export const t=<Header>'])assert.throws(()=>project({[entry]:code}))
})
