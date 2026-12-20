use super::*;
use hoop_core::{CommitId, Iteration, library::Edit};

#[test]
fn missing_deletion_cannot_consume_frame_numbers() -> Result<()> {
    let store = Store::open(":memory:")?;
    let mut library = store.load()?;
    store.save(library.add(local_project("Design".into())))?;
    let missing = FrameId {
        project: ProjectId(1),
        number: 100,
    };
    assert!(store.save(Change::DeleteFrame(missing)).is_err());
    assert_eq!(store.load()?.projects[0].project.next_number(), 0);
    Ok(())
}

#[test]
fn inconsistent_revision_cannot_replace_the_published_frame() -> Result<()> {
    let store = Store::open(":memory:")?;
    let mut library = store.load()?;
    store.save(library.add(local_project("Design".into())))?;
    let project = ProjectId(1);
    let bounds =
        Bounds::new(CanvasPoint { x: 0., y: 0. }, 100., 80.).map_err(|_| Error::InvalidQuery)?;
    let make = Edit::Create {
        name: "Original".into(),
        bounds,
        content: String::new(),
    };
    store.save(
        library
            .commit(project, vec![make], "initial", 1)
            .ok_or(Error::InvalidQuery)?,
    )?;

    let id = FrameId { project, number: 0 };
    let rename = Edit::Update {
        id,
        name: Some("New".into()),
        bounds: None,
        content: None,
    };
    let Some(Change::Commit(mut revisions)) = library.commit(project, vec![rename], "rename", 2)
    else {
        return Err(Error::InvalidQuery);
    };
    revisions[0].log.iteration = Iteration(1);
    assert!(store.save(Change::Commit(revisions)).is_err());

    let saved = store.load()?;
    assert_eq!(saved.projects[0].project.frame_name(id), Some("Original"));
    assert_eq!(saved.projects[0].log.len(), 1);
    assert_eq!(saved.projects[0].last_commit, CommitId(1));
    Ok(())
}

#[test]
fn skipped_commits_and_repeated_iterations_leave_history_retryable() -> Result<()> {
    let store = Store::open(":memory:")?;
    let mut library = store.load()?;
    store.save(library.add(local_project("Design".into())))?;
    let project = ProjectId(1);
    let id = FrameId { project, number: 0 };
    let bounds =
        Bounds::new(CanvasPoint { x: 0., y: 0. }, 100., 80.).map_err(|_| Error::InvalidQuery)?;
    let create = |name: &str| Edit::Create {
        name: name.into(),
        bounds,
        content: String::new(),
    };
    store.save(
        library
            .commit(project, vec![create("A")], "first", 1)
            .ok_or(Error::InvalidQuery)?,
    )?;
    let second = library
        .commit(project, vec![create("B")], "second", 2)
        .ok_or(Error::InvalidQuery)?;
    let rename = || Edit::Update {
        id,
        name: Some("Cover".into()),
        bounds: None,
        content: None,
    };
    let change = library
        .commit(project, vec![rename()], "third", 3)
        .ok_or(Error::InvalidQuery)?;
    assert!(store.save(change).is_err());
    assert_eq!(store.load()?.projects[0].last_commit, CommitId(1));

    store.save(second)?;
    let mut current = store.load()?;
    let Some(Change::Commit(mut stale)) = current.commit(project, vec![rename()], "third", 3)
    else {
        return Err(Error::InvalidQuery);
    };
    stale[0].log.iteration = Iteration(1);
    stale[0].meta.iteration = Iteration(1);
    assert!(store.save(Change::Commit(stale)).is_err());

    let mut restored = store.load()?;
    assert_eq!(restored.projects[0].last_commit, CommitId(2));
    assert_eq!(restored.projects[0].project.frame_name(id), Some("A"));
    store.save(
        restored
            .commit(project, vec![rename()], "third", 3)
            .ok_or(Error::InvalidQuery)?,
    )?;
    let saved = store.load()?;
    assert_eq!(saved.projects[0].project.frame_name(id), Some("Cover"));
    assert_eq!(saved.projects[0].log.len(), 3);
    Ok(())
}
