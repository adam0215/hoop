// Live playback only needs virtual import resolution. Keep the TypeScript
// compiler out of that worker and off the initial render path.
import { posix as path } from 'node:path'

export const external = new Set(['react', 'react/jsx-runtime', '@hoop/sdk'])
export function resolve(files, owner, spec) {
  if (external.has(spec)) return spec
  const name = spec.startsWith('@/')
    ? spec.slice(2)
    : spec.startsWith('.')
      ? path.join(path.dirname(owner), spec)
      : null
  if (name)
    for (const candidate of [name, name + '.tsx', name + '/index.tsx']) {
      if (Object.hasOwn(files, candidate) && candidate !== 'DESIGN.md') return candidate
    }
  throw new Error(owner + ': unresolved project import ' + spec)
}
