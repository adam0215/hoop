import { readFileSync, readdirSync } from 'node:fs'
import { createRequire } from 'node:module'
import { dirname, join } from 'node:path'
import ts from 'typescript'
import { project, resolve } from './project.mjs'

// Load trusted inputs once. Even triple-slash directives, import types and JSX
// pragmas must go through the in-memory host below, never a disk-backed host.
const require = createRequire(import.meta.url)
const lib = dirname(require.resolve('typescript'))
const react = dirname(require.resolve('@types/react/package.json'))
const css = dirname(require.resolve('csstype/package.json'))
const trusted = new Map([
  ['/sdk.tsx', readFileSync(new URL('./sdk.tsx', import.meta.url), 'utf8')],
  ['/asset.d.ts', 'declare const url: string; export default url'],
  ['/csstype.d.ts', readFileSync(join(css, 'index.d.ts'), 'utf8')],
])
for (const name of ['index.d.ts', 'global.d.ts', 'jsx-runtime.d.ts']) {
  trusted.set('/react/' + name, readFileSync(join(react, name), 'utf8'))
}
for (const name of readdirSync(lib)) {
  if (/^lib\.(es|dom|decorators).*\.d\.ts$/.test(name)) {
    trusted.set('/lib/' + name, readFileSync(join(lib, name), 'utf8'))
  }
}

const options = {
  noEmit: true,
  strict: true,
  skipLibCheck: true,
  types: [],
  lib: ['lib.es2023.d.ts', 'lib.dom.d.ts', 'lib.dom.iterable.d.ts'],
  libReplacement: false,
  target: ts.ScriptTarget.ES2023,
  module: ts.ModuleKind.ESNext,
  moduleResolution: ts.ModuleResolutionKind.Bundler,
  moduleDetection: ts.ModuleDetectionKind.Force,
  allowImportingTsExtensions: true,
  jsx: ts.JsxEmit.ReactJSX,
  noUncheckedSideEffectImports: true,
}

function modulePath(files, owner, spec) {
  if (spec === 'react') return '/react/index.d.ts'
  if (spec === 'react/jsx-runtime') return '/react/jsx-runtime.d.ts'
  if (spec === '@hoop/sdk') return '/sdk.tsx'
  if (owner === '/react/jsx-runtime.d.ts' && spec === './') return '/react/index.d.ts'
  if (owner === '/react/index.d.ts' && spec === 'csstype') return '/csstype.d.ts'
  const dep = resolve(files, owner.slice(1), spec)
  return dep.startsWith('assets/') ? '/asset.d.ts' : '/' + dep
}

let builder
let version = 0

function compilerHost(files, sources, pathsChanged) {
  const readFile = (name) => trusted.get(name) ?? sources.get(name)
  return {
    getDefaultLibFileName: () => '/lib/lib.es2023.d.ts',
    getCurrentDirectory: () => '/',
    getCanonicalFileName: (name) => name,
    useCaseSensitiveFileNames: () => true,
    getNewLine: () => '\n',
    writeFile: () => {},
    readFile,
    fileExists: (name) => readFile(name) !== undefined,
    getSourceFile(name, target) {
      const source = readFile(name)
      if (source === undefined) return
      const old = builder?.getSourceFile(name)
      if (old?.text === source) return old
      const file = ts.createSourceFile(name, source, target, true)
      file.version = String(++version)
      return file
    },
    hasInvalidatedResolutions: () => pathsChanged,
    resolveTypeReferenceDirectives: (names) => names.map(() => undefined),
    resolveModuleNames(names, owner) {
      return names.map((spec) => {
        const resolvedFileName = modulePath(files, owner, spec)
        const extension = resolvedFileName.endsWith('.tsx') ? ts.Extension.Tsx : ts.Extension.Dts
        return { resolvedFileName, extension }
      })
    },
  }
}

function report(diagnostic) {
  const { file, start, code, messageText } = diagnostic
  const message = 'TS' + code + ': ' + ts.flattenDiagnosticMessageText(messageText, ' ')
  if (!file || start === undefined) throw new Error(message)
  const { line, character } = file.getLineAndCharacterOfPosition(start)
  throw new Error(`${file.fileName.slice(1)}:${line + 1}:${character + 1}: ${message}`)
}

// Keep just the last compilation. The builder rechecks affected dependents and
// retains diagnostics for unchanged files, including after a rejected edit.
export function check(files) {
  const graph = project(files)
  const sources = new Map()
  for (const name of Object.keys(graph)) {
    if (!name.startsWith('assets/') && name.endsWith('.tsx')) sources.set('/' + name, files[name])
  }
  const roots = ['/sdk.tsx', ...sources.keys()]
  const previous = builder?.getProgram().getRootFileNames()
  const changed = roots.length !== previous?.length || roots.some((name, i) => name !== previous[i])
  builder = ts.createSemanticDiagnosticsBuilderProgram(
    roots,
    options,
    compilerHost(files, sources, changed),
    builder,
  )
  const error =
    builder.getSyntacticDiagnostics()[0] ??
    builder.getGlobalDiagnostics()[0] ??
    builder.getSemanticDiagnostics()[0]
  if (error) report(error)
  return graph
}
