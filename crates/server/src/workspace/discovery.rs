use crate::arguments::string;
use hoop_core::{
    library::Entry,
    workspace::{EMPTY, Files, path},
};
use hoop_runtime::Renderer;
use serde_json::{Value, json};
use std::{cell::RefCell, collections::BTreeMap, rc::Rc};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Discovery {
    Project(Project),
    Module(Module),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Project {
    GetProjectContext,
    ListModules,
    ListComponents,
    ListInstances,
    ListTokens,
    ListAssets,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Module {
    Source,
    Component,
    Dependencies,
    Usages,
}

pub(super) fn inspect(renderer: &Renderer, files: &Files, validate: bool) -> Result<Value, String> {
    let sources: BTreeMap<_, _> = files
        .iter()
        .filter(|(k, _)| !k.starts_with("legacy/"))
        .map(|(k, s)| (k, s.as_ref()))
        .collect();
    if sources.is_empty() {
        return Ok(json!({}));
    }
    let mut request = json!({"op":"inspect","files":sources});
    if validate {
        request["validate"] = true.into();
    }
    renderer.request(&request)
}

// The serial MCP worker keeps only its last discovery graph. Key it by the
// immutable inputs, not a generation that can be reused after reopening.
#[derive(PartialEq)]
struct Sources {
    live: Files,
    pinned: BTreeMap<String, Files>,
}

impl Sources {
    fn new(e: &Entry) -> Self {
        let mut live = e.files.clone();
        let mut pinned = BTreeMap::new();
        for (id, m) in &e.metadata {
            let file = path(*id);
            let files = if m.pinned {
                pinned
                    .entry(file.clone())
                    .or_insert_with(|| m.dependencies.clone())
            } else {
                &mut live
            };
            files.insert(
                file,
                if m.content.is_empty() {
                    EMPTY.into()
                } else {
                    m.content.clone()
                },
            );
        }
        Self { live, pinned }
    }

    fn graph(self, renderer: &Renderer) -> Result<Rc<Value>, String> {
        thread_local! {
            static LAST: RefCell<Option<(Sources, Rc<Value>)>> = const { RefCell::new(None) };
        }
        if let Some(graph) = LAST.with_borrow(|last| {
            last.as_ref()
                .filter(|(sources, _)| *sources == self)
                .map(|(_, g)| g.clone())
        }) {
            return Ok(graph);
        }
        let mut graph = inspect(renderer, &self.live, false)?;
        // A restored frame can use a deleted module or a different version
        // of the same path. Its edges must not count as live module usages.
        for (file, snapshot) in &self.pinned {
            let mut isolated = inspect(renderer, snapshot, false)?;
            let node = isolated.get_mut(file).ok_or("Missing pinned frame")?;
            node["pinned_dependencies"] = true.into();
            graph[file] = node.take();
        }
        let graph = Rc::new(graph);
        LAST.set(Some((self, graph.clone())));
        Ok(graph)
    }
}

pub(crate) fn discover(
    tool: Discovery,
    v: &Value,
    e: &Entry,
    renderer: &Renderer,
) -> Result<Value, String> {
    let sources = Sources::new(e);
    match tool {
        Discovery::Module(query) => module(query, string(v, "path")?, sources, renderer),
        Discovery::Project(query) => project(query, e, sources.graph(renderer)?.as_ref()),
    }
}

fn module(tool: Module, p: &str, sources: Sources, renderer: &Renderer) -> Result<Value, String> {
    let source = sources
        .live
        .get(p)
        .or_else(|| sources.pinned.get(p)?.get(p))
        .ok_or("Unknown file")?
        .clone();
    if p.starts_with("legacy/") {
        return Ok(match tool {
            Module::Usages => json!({"usages":[]}),
            Module::Dependencies => json!({"imports":[],"dependencies":[]}),
            Module::Source => json!({"path":p,"content":source.as_ref(),"metadata":null}),
            Module::Component => {
                return Err("Archived source is only available via get_module".into());
            }
        });
    }
    let g = sources.graph(renderer)?;
    let node = g.get(p).ok_or("Missing module")?;
    Ok(match tool {
        Module::Usages => json!({"usages":node["usages"]}),
        Module::Dependencies => {
            json!({"imports":node["imports"],"dependencies":node["dependencies"]})
        }
        Module::Source | Module::Component => {
            json!({"path":p,"content":source.as_ref(),"metadata":node})
        }
    })
}

fn project(tool: Project, e: &Entry, g: &Value) -> Result<Value, String> {
    let mut list = Vec::new();
    for (p, node) in g.as_object().ok_or("Invalid graph")? {
        match tool {
            Project::ListAssets => {
                if p.starts_with("assets/") {
                    list.push(json!({"path":p,"usages":node["usages"]}));
                }
            }
            Project::ListInstances => {
                for instance in node["instances"].as_array().into_iter().flatten() {
                    list.push(json!({"path":p,"instance":instance}));
                }
            }
            Project::ListTokens | Project::ListComponents => {
                for decl in node["declarations"].as_array().into_iter().flatten() {
                    if matches!((tool, decl["kind"].as_str()),
                        (Project::ListTokens, Some("tokens" | "modes")) | (Project::ListComponents, Some("component"))) {
                        list.push(json!({"path":p,"declaration":decl,"usages":node["usages"]}));
                    }
                }
            }
            Project::GetProjectContext | Project::ListModules => list.push(json!({"path":p,"imports":node["imports"],"exports":node["declarations"],
                "instances":node["instances"].as_array().map(Vec::len),"uses":node["usages"].as_array().map(Vec::len)})),
        }
    }
    let mut result =
        json!({"project":e.project.id().0,"name":e.details.name,"items":list,"instructions":null});
    if tool == Project::GetProjectContext {
        result["instructions"] = json!(e.files.get("DESIGN.md").map(|s| s.as_ref()));
        result["archives"] = json!(
            e.files
                .keys()
                .filter(|p| p.starts_with("legacy/"))
                .collect::<Vec<_>>()
        );
        result["frames"] = Value::Array(e.project.scene().0.iter().map(|f| {
            let m = e.meta(f.id);
            json!({"frame":f.id.number,"path":path(f.id),"name":e.project.frame_name(f.id),
                "iteration":m.map_or(0, |m| m.iteration.0),"pinned_dependencies":m.is_some_and(|m| m.pinned),
                "breakpoints":m.map(|m| &m.breakpoints)})
        }).collect());
    }
    Ok(result)
}
