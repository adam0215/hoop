import ts from 'typescript'
import { posix as path } from 'node:path'
import { createHash, randomUUID } from 'node:crypto'

const external = new Set(['react', 'react/jsx-runtime', '@hoop/sdk'])
const fail = message => { throw new Error(message) }
const asts = new Map()
const valid = /^(frames|components|tokens|modules)\/[\w./-]+\.tsx$/
export function resolve(files, owner, spec) {
  if (external.has(spec)) return spec
  const name = spec.startsWith('@/') ? spec.slice(2) :
    spec.startsWith('.') ? path.join(path.dirname(owner), spec) : null
  if (name) for (const candidate of [name, name + '.tsx', name + '/index.tsx']) {
    if (Object.hasOwn(files, candidate) && candidate !== 'DESIGN.md') return candidate
  }
  fail(owner + ': unresolved project import ' + spec)
}

const sdkKinds = new Set(['component', 'tokens', 'modes', 'asset', 'frame'])

// Keep the richer SDK records for discovery. Ordinary exports only need their
// public name, including aliases, destructured bindings and default exports.
function declarationsOf(root) {
  const aliases = new Map()
  for (const node of root.statements) {
    if (!ts.isImportDeclaration(node) || node.moduleSpecifier.text !== '@hoop/sdk') continue
    const names = node.importClause?.namedBindings
    if (names && ts.isNamedImports(names)) {
      for (const name of names.elements) aliases.set(name.name.text, (name.propertyName ?? name.name).text)
    } else if (names) {
      for (const kind of sdkKinds) aliases.set(names.name.text + '.' + kind, kind)
    }
  }

  const declarations = new Map()
  function record(name, value, exported) {
    if (value && ts.isCallExpression(value)) {
      const callee = value.expression.getText(root)
      const kind = aliases.get(callee) ?? callee
      if (sdkKinds.has(kind)) {
        const definition = kind === 'frame' ? undefined : value.arguments[0]?.getText(root)
        declarations.set(name, { kind, name, definition })
        return
      }
    }
    if (exported && !declarations.has(name)) declarations.set(name, { kind: 'export', name })
  }

  function variable({ name, initializer }, exported) {
    if (ts.isIdentifier(name)) record(name.text, initializer, exported)
    else for (const item of name.elements) if (ts.isBindingElement(item)) variable(item, exported)
  }

  for (const node of root.statements) {
    const exported = node.modifiers?.some(m => m.kind === ts.SyntaxKind.ExportKeyword)
    if (ts.isVariableStatement(node)) {
      for (const item of node.declarationList.declarations) variable(item, exported)
    } else if (ts.isExportAssignment(node)) {
      record('default', node.expression, true)
    } else if (ts.isExportDeclaration(node)) {
      const clause = node.exportClause
      if (clause && ts.isNamedExports(clause)) {
        for (const item of clause.elements) record(item.name.text, undefined, true)
      } else {
        record(clause?.name.text ?? '*', undefined, true)
      }
    } else if (exported) {
      const isDefault = node.modifiers.some(m => m.kind === ts.SyntaxKind.DefaultKeyword)
      if (isDefault || node.name) record(isDefault ? 'default' : node.name.text, undefined, true)
    }
  }
  return [...declarations.values()]
}

function analyze(file, source) {
  const cached = asts.get(file)
  if (cached?.source === source) return cached
  const root = ts.createSourceFile(file, source, ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX)
  if (root.parseDiagnostics.length) fail(file + ': ' + ts.flattenDiagnosticMessageText(root.parseDiagnostics[0].messageText, ' '))
  const imports = [], instances = []
  const text = node => node?.getText(root)
  function visit(node) {
    if (ts.isImportDeclaration(node) || ts.isExportDeclaration(node) || ts.isImportTypeNode(node)) {
      const spec = ts.isImportTypeNode(node) ? node.argument.literal : node.moduleSpecifier
      if (spec) imports.push({ spec: spec.text, start: spec.getStart(root), end: spec.end })
    }
    if (ts.isImportEqualsDeclaration(node) || (ts.isCallExpression(node) &&
        (node.expression.kind === ts.SyntaxKind.ImportKeyword || text(node.expression) === 'require'))) {
      fail(file + ': use static imports')
    }
    if (ts.isJsxSelfClosingElement(node) || ts.isJsxOpeningElement(node)) {
      const attr = name => node.attributes.properties.find(p => ts.isJsxAttribute(p) && text(p.name) === name)
      const instance = attr('instanceId')
      if (instance) {
        const value = instance.initializer
        const id = value && ts.isJsxExpression(value) ? value.expression : value
        if (!id || !ts.isStringLiteral(id) || !id.text || instances.some(i => i.id === id.text))
          fail(file + ': instanceId must be a unique string literal')
        const override = attr('overrides')
        const tag = node.tagName
        const tags = [tag]
        if (ts.isJsxOpeningElement(node)) tags.push(node.parent.closingElement.tagName)
        instances.push({
          id: id.text, component: text(tag), overrides: text(override?.initializer),
          start: override?.getStart(root) ?? node.attributes.end,
          end: override?.end ?? node.attributes.end,
          tags: tags.map(t => [t.getStart(root), t.end]),
        })
      }
    }
    ts.forEachChild(node, visit)
  }
  visit(root)
  const record = { file, source, root, imports, declarations: declarationsOf(root), instances }
  if (asts.size >= 128) asts.delete(asts.keys().next().value)
  asts.set(file, record)
  return record
}

export function project(files) {
  const nodes = Object.create(null)
  const visiting = new Set()
  function scan(file) {
    if (visiting.has(file)) fail('Import cycle at ' + file)
    if (nodes[file]) return nodes[file]
    visiting.add(file)
    const source = files[file]
    // Match storage's manifest validation before accepting any project file.
    if (typeof source !== 'string' || file.length > 200 || /[\\:\0]/.test(file) ||
        file.startsWith('legacy/') || file.split('/').some(part => !part || part === '.' || part === '..')) {
      fail('Invalid file ' + file)
    }
    let declarations = [], instances = [], imports = []
    if (/^assets\/[\w./-]+$/.test(file)) {
      if (!/^data:(image\/(png|jpeg|webp|gif|avif)|font\/(woff2?|ttf));base64,[A-Za-z0-9+/]+=*$/.test(source))
        fail('Expected a base64 image or font data URL for ' + file)
    } else if (file !== 'DESIGN.md') {
      if (!valid.test(file) || Buffer.byteLength(source) > 65536) fail('Expected a .tsx project file up to 64 KiB: ' + file)
      const meta = analyze(file,source)
      declarations = meta.declarations
      instances = meta.instances.map(({id,component,overrides})=>({id,component,overrides}))
      imports = [...new Set(meta.imports.map(i=>resolve(files,file,i.spec)).filter(k=>!external.has(k)))]
      if (imports.some(k=>k.startsWith('frames/'))) fail('Import a component instead of a frame')
    }
    const dependencies = new Set(imports)
    for (const dep of imports) for (const child of scan(dep).dependencies) dependencies.add(child)
    visiting.delete(file)
    return nodes[file] = {file, imports, dependencies:[...dependencies].sort(), declarations, instances, usages:[]}
  }
  for (const name of Object.keys(files)) scan(name)
  for (const node of Object.values(nodes)) for (const dep of node.dependencies) nodes[dep].usages.push(node.file)
  return nodes
}

function replace(source, edits) {
  for (const [start,end,value] of edits.sort((a,b)=>b[0]-a[0])) source = source.slice(0,start)+value+source.slice(end)
  return source
}

// Pin an independent module closure. Edits to the original files can no longer
// reach the detached component, even through relative imports or shared tokens.
export function freeze(files, entry, owner, instanceId) {
  const graph = project(files)
  const paths = [entry, ...graph[entry].dependencies]
  // Edits receive only the current frame's dependencies. A fresh namespace
  // also protects previous forks outside that snapshot after a restore.
  const key = JSON.stringify([owner, instanceId, randomUUID()])
  const hash = createHash('sha256').update(key).digest('hex').slice(0, 32)
  const target = p => (p.startsWith('assets/') ? 'assets/' : 'modules/') + 'frozen/' + hash + '/' + p
  for (const p of paths) {
    if (Object.hasOwn(files, target(p))) fail('Detach would overwrite ' + target(p))
    if (target(p).length > 200) fail('Detached path too long for ' + p)
  }
  const copies = {}
  for (const p of paths) {
    if (p.startsWith('assets/')) copies[target(p)] = files[p]
    else copies[target(p)] = replace(files[p],analyze(p,files[p]).imports.flatMap(({spec,start,end})=>{
      const dep=resolve(files,p,spec)
      return external.has(dep) ? [] : [[start,end,JSON.stringify('@/'+target(dep))]]
    }))
  }
  return {copies, root:target(entry)}
}

// Bind only this frame. Checking references by symbol keeps other instances,
// shorthand expressions and type uses, without counting shadowed names.
function pruneImports(files, root, dep, item) {
  const file = root.fileName
  const service = ts.createLanguageService({
    getCompilationSettings: () => ({ noLib: true, noResolve: true, types: [], jsx: ts.JsxEmit.ReactJSX }),
    getCurrentDirectory: () => '/',
    getDefaultLibFileName: () => '',
    getScriptFileNames: () => [file],
    getScriptVersion: () => '1',
    getScriptSnapshot: name => name === file ? ts.ScriptSnapshot.fromString(root.text) : undefined,
    fileExists: name => name === file,
    readFile: name => name === file ? root.text : undefined,
    resolveModuleNames: names => names.map(() => undefined),
    resolveTypeReferenceDirectives: names => names.map(() => undefined),
  })
  const tags = new Set(item.tags.map(([start]) => start))
  function used(name) {
    const pos = name.getStart(root)
    const refs = service.getReferencesAtPosition(file, pos)
    if (name.text === item.component && !refs?.some(r => tags.has(r.textSpan.start)))
      fail('Detach requires a directly imported component')
    return refs?.some(r => r.textSpan.start !== pos && !tags.has(r.textSpan.start))
  }

  const edits = []
  try {
    for (const node of root.statements) {
      if (!ts.isImportDeclaration(node) || resolve(files, file, node.moduleSpecifier.text) !== dep) continue
      const clause = node.importClause
      if (!clause) continue
      const kept = []
      if (clause.name && used(clause.name)) kept.push(clause.name.getText(root))
      const names = clause.namedBindings
      if (names && ts.isNamedImports(names)) {
        const live = names.elements.filter(e => used(e.name))
        if (live.length) kept.push('{ ' + live.map(e => e.getText(root)).join(', ') + ' }')
      } else if (names && used(names.name)) {
        kept.push(names.getText(root))
      }
      if (!kept.length) edits.push([node.getStart(root), node.end, ''])
      else edits.push([clause.getStart(root), clause.end, (clause.isTypeOnly ? 'type ' : '') + kept.join(', ')])
    }
    return edits
  } finally {
    service.dispose()
  }
}

export function editInstance(files, file, id, action, values) {
  const source = files[file]
  const { root, instances } = analyze(file, source)
  const item = instances.find(i => i.id === id)
  if (!item) fail('No such instance')
  if (action === 'override' || action === 'reset') {
    if (action === 'override' && (!values || typeof values !== 'object' || Array.isArray(values)))
      fail('Expected overrides object')
    const { start, end } = item
    if (action === 'reset') {
      const from = start !== end && source[start - 1] === ' ' ? start - 1 : start
      return { [file]: replace(source, [[from, end, '']]) }
    }
    const attr = (start === end ? ' ' : '') + 'overrides={' + JSON.stringify(values) + '}'
    return { [file]: replace(source, [[start, end, attr]]) }
  }
  if (action !== 'detach') fail('Unknown instance action')
  for (const node of root.statements.filter(ts.isImportDeclaration)) {
    const clause = node.importClause
    const named = clause?.namedBindings
    const binding = named && ts.isNamedImports(named) && named.elements.find(e => e.name.text === item.component)
    if (!binding && clause?.name?.text !== item.component) continue
    const dep = resolve(files, file, node.moduleSpecifier.text)
    if (external.has(dep) || dep.startsWith('assets/')) fail('Detach requires a project component')
    const { copies, root: frozen } = freeze(files, dep, file, id)
    const local = 'Detached_' + createHash('sha256').update(source + id).digest('hex').slice(0, 12)
    const symbol = binding ? '{' + (binding.propertyName ?? binding.name).getText(root) + ' as ' + local + '}' : local
    const header = 'import ' + symbol + ' from "@/' + frozen + '"\n'
    const edits = pruneImports(files, root, dep, item)
    for (const [start, end] of item.tags) edits.push([start, end, local])
    return { ...copies, [file]: header + replace(source, edits) }
  }
  fail('Detach requires a directly imported component')
}
