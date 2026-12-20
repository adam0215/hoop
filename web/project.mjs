import ts from 'typescript'
import { posix as path } from 'node:path'
import { createHash } from 'node:crypto'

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

function analyze(file, source) {
  const cached = asts.get(file)
  if (cached?.source === source) return cached
  const root = ts.createSourceFile(file, source, ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX)
  if (root.parseDiagnostics.length) fail(file + ': ' + ts.flattenDiagnosticMessageText(root.parseDiagnostics[0].messageText, ' '))
  const imports = [], declarations = [], instances = []
  const text = node => node?.getText(root)
  function visit(node) {
    if (ts.isImportDeclaration(node) || ts.isExportDeclaration(node)) {
      const spec = node.moduleSpecifier
      if (spec) imports.push({spec: spec.text, start:spec.getStart(root), end:spec.end})
    }
    if (ts.isCallExpression(node) && (node.expression.kind === ts.SyntaxKind.ImportKeyword || text(node.expression) === 'require'))
      fail(file + ': use static imports')
    if (ts.isVariableDeclaration(node) && node.initializer && ts.isCallExpression(node.initializer)) {
      const call = node.initializer
      const kind = text(call.expression)
      if (['component','tokens','modes','asset','frame'].includes(kind)) {
        declarations.push({kind, name:text(node.name), definition:kind === 'frame' ? undefined : text(call.arguments[0])})
      }
    }
    if (ts.isJsxSelfClosingElement(node) || ts.isJsxOpeningElement(node)) {
      const attr = name => node.attributes.properties.find(p => ts.isJsxAttribute(p) && text(p.name) === name)
      const id = attr('instanceId')?.initializer
      if (id) {
        if (!ts.isStringLiteral(id) || !id.text || instances.some(i => i.id === id.text))
          fail(file + ': instanceId must be a unique string literal')
        const override = attr('overrides')
        const tag = node.tagName
        instances.push({id:id.text, component:text(tag), overrides:text(override?.initializer), start:override?.getStart(root) ?? node.attributes.end, end:override?.end ?? node.attributes.end,
          tags:[tag, ...(ts.isJsxOpeningElement(node) ? [node.parent.closingElement.tagName] : [])].map(t=>[t.getStart(root),t.end])})
      }
    }
    ts.forEachChild(node, visit)
  }
  visit(root)
  const record = {file,source,root,imports,declarations,instances}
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
    if (typeof source !== 'string' || path.normalize(file) !== file || file.includes('..') || file.length > 200)
      fail('Invalid file ' + file)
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
export function freeze(files, entry) {
  const graph = project(files)
  const paths = [entry, ...graph[entry].dependencies]
  const hash = createHash('sha256').update(JSON.stringify(paths.map(p=>[p,files[p]]))).digest('hex').slice(0,24)
  const target = p => (p.startsWith('assets/') ? 'assets/' : 'modules/') + 'frozen/' + hash + '/' + p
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

export function editInstance(files, file, id, action, values) {
  const {root,instances} = analyze(file,files[file])
  const item = instances.find(i=>i.id===id)
  if (!item) fail('No such instance')
  if (action === 'override' || action === 'reset') {
    if (action === 'override' && (!values || typeof values !== 'object' || Array.isArray(values))) fail('Expected overrides object')
    const attr = action === 'reset' ? '' : ' overrides={' + JSON.stringify(values) + '}'
    return {[file]:replace(files[file],[[item.start,item.end,attr]])}
  }
  if (action !== 'detach') fail('Unknown instance action')
  for (const node of root.statements.filter(ts.isImportDeclaration)) {
    const clause = node.importClause
    const named = clause?.namedBindings
    const binding = named && ts.isNamedImports(named) && named.elements.find(e=>e.name.text===item.component)
    if (!binding && clause?.name?.text !== item.component) continue
    const {copies,root:dep} = freeze(files,resolve(files,file,node.moduleSpecifier.text))
    const local = 'Detached_' + createHash('sha256').update(files[file]+id).digest('hex').slice(0,12)
    const symbol = binding ? '{'+(binding.propertyName ?? binding.name).text+' as '+local+'}' : local
    const header = 'import '+symbol+' from "@/'+dep+'"\n'
    return {...copies,[file]:header+replace(files[file],item.tags.map(([a,b])=>[a,b,local]))}
  }
  fail('Detach requires a directly imported component')
}
