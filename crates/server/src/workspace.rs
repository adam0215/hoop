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
    library::{Change, Entry, Library, Revision},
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
    draft.projects.push(Entry {
        files: e.files.clone(),
        generation: e.generation,
        last_commit: e.last_commit,
        activity: Default::default(),
        project: e.project.clone(),
        metadata: e.metadata.clone(),
        details: e.details.clone(),
        camera: e.camera,
        comments: Vec::new(),
        log: if let Some((id, iteration)) = scope.version {
            e.log
                .iter()
                .rev()
                .find(|row| row.frame == id && row.iteration == iteration)
        } else {
            e.log.last()
        }
        .cloned()
        .into_iter()
        .collect(),
    });
    Ok(Output {
        draft: Some(Box::new(draft)),
        ..Value::Null.into()
    })
}
