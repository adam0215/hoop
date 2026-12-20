//! Snapshot on the UI thread, prepare on the MCP worker and publish only
//! if no intervening edit has invalidated the prepared changes.
mod discovery;
mod prepare;
mod stage;

#[cfg(test)]
mod tests;

use crate::{
    Output,
    arguments::{frame, int},
    tools::Action,
};
use hoop_core::{
    FrameId, Iteration, ProjectId,
    library::{Change, Library, Revision},
    workspace::Files,
};
use serde_json::Value;

pub(crate) use discovery::{Discovery, Module, Project, discover};
pub(crate) use prepare::{Preparation, process};

pub(crate) const MAX_FILES: usize = 256;

/// Keep large edit batches on the worker. The UI only needs a project key
/// and, for historical previews, the exact version to include.
#[derive(Clone, Copy)]
pub(crate) struct Scope {
    project: ProjectId,
    version: Option<(FrameId, Iteration)>,
}

impl Scope {
    pub(crate) fn parse(v: &Value) -> Result<Self, String> {
        let project = ProjectId(int(v, "project")?);
        let version = if v.get("iteration").is_some() {
            Some((frame(v)?, Iteration(int(v, "iteration")?)))
        } else {
            None
        };
        Ok(Self { project, version })
    }
}

pub(crate) enum Phase {
    Normal(Action, Value),
    Discover(Scope),
    Read(Scope),
    Publish(Box<Batch>),
}

pub struct Batch {
    project: ProjectId,
    generation: u64,
    files: Files,
    revisions: Vec<Revision>,
    result: Value,
}

impl Batch {
    pub fn publish(
        self,
        lib: &mut Library,
        mut save: impl FnMut(Change),
    ) -> Result<Output, String> {
        let id = self.project;
        if lib
            .entry(id)
            .is_none_or(|e| e.generation != self.generation)
        {
            return Err(
                "Project changed during validation. Read the current project and retry.".into(),
            );
        }
        let change = lib
            .publish(id, self.revisions, Some(self.files))
            .ok_or("Project changed")?;
        save(change);
        Ok(self.result.into())
    }
}

pub(crate) fn snapshot(scope: Scope, lib: &Library) -> Result<Output, String> {
    let e = lib.entry(scope.project).ok_or("Unknown project")?;
    let mut draft = Library::default();
    draft.projects.push(e.workspace_snapshot(scope.version));
    Ok(Output {
        draft: Some(Box::new(draft)),
        ..Value::Null.into()
    })
}
