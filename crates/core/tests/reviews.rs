use hoop_core::{
    Bounds, CanvasPoint, CommentId, CommitId, FrameId, FramePoint, Iteration, ProjectId,
    library::{Change, Details, Edit, Library},
};

#[test]
fn invalid_batches_and_out_of_bounds_anchors_leave_no_partial_state() -> Result<(), &'static str> {
    let mut library = Library::default();
    library.register("Reviewer");
    library.add(Details {
        name: "Review".into(),
        thread: None,
        created: 1,
        date: String::new(),
    });
    let project = ProjectId(1);
    let id = FrameId { project, number: 0 };
    let base = CanvasPoint { x: 2., y: 3. };
    let point = FramePoint { x: 2., y: 3. };
    let make = Edit::Create {
        name: "Cover".into(),
        bounds: Bounds::new(base, 100., 80.).map_err(|_| "bounds")?,
        content: "a".into(),
    };
    let rename = |id| Edit::Update {
        id,
        name: Some("Page one".into()),
        bounds: None,
        content: None,
    };
    let missing = FrameId { number: 4, ..id };
    assert!(
        library
            .commit(project, vec![make.clone(), rename(missing)], "invalid", 1)
            .is_none()
    );
    assert!(
        library
            .entry(project)
            .ok_or("entry")?
            .project
            .frame(id)
            .is_none()
    );
    let Some(Change::Commit(initial)) = library.commit(project, vec![make, rename(id)], "valid", 2)
    else {
        return Err("commit failed");
    };
    assert_eq!(initial.len(), 1);
    assert_eq!(initial[0].log.iteration, Iteration(1));
    assert_eq!(initial[0].name, "Page one");
    assert!(library.comment(id, point, None, "  ", 5).is_none());
    assert!(
        library
            .comment(id, point, Some((99., 5.)), "outside", 5)
            .is_none()
    );
    assert!(
        library
            .comment(id, point, Some((1., f64::NAN)), "invalid", 5)
            .is_none()
    );
    assert!(
        library
            .comment(id, FramePoint { x: -1., y: 0. }, None, "negative", 5)
            .is_none()
    );
    assert!(library.comment(id, point, None, "newest", 6).is_some());
    assert!(library.comment(id, point, None, "oldest", 5).is_some());
    let comments = &library.entry(project).ok_or("entry")?.comments;
    assert_eq!(comments[0].text, "oldest");
    assert_eq!(comments[1].text, "newest");
    assert_eq!(library.last_comment, CommentId(2));
    Ok(())
}

#[test]
fn commit_numbers_survive_deletion_and_ignore_unpublished_batches() -> Result<(), &'static str> {
    let mut library = Library::default();
    library.add(Details {
        name: "Review".into(),
        thread: None,
        created: 1,
        date: String::new(),
    });
    let project = ProjectId(1);
    let make = Edit::Create {
        name: "Cover".into(),
        bounds: Bounds::new(CanvasPoint { x: 0., y: 0. }, 100., 80.).map_err(|_| "bounds")?,
        content: "a".into(),
    };
    let rows = library
        .stage(project, vec![make.clone(), make.clone()], "both", 1)
        .ok_or("stage")?;
    let first = rows[0].frame.id;
    let second = rows[1].frame.id;
    assert!(rows.iter().all(|rev| rev.log.commit == CommitId(1)));
    assert_eq!(library.projects[0].last_commit, CommitId(0));
    library
        .publish(project, rows, Some(Default::default()))
        .ok_or("publish")?;

    let rename = Edit::Update {
        id: first,
        name: Some("New".into()),
        bounds: None,
        content: None,
    };
    let stale = library
        .stage(project, vec![rename.clone()], "preview", 2)
        .ok_or("preview")?;
    library
        .commit(project, vec![rename], "publish", 3)
        .ok_or("commit")?;
    assert!(library.publish(project, stale, None).is_none());
    assert_eq!(library.projects[0].log.len(), 3);
    library.delete_frame(first).ok_or("delete newest")?;
    assert_eq!(library.projects[0].log[0].commit, CommitId(1));
    assert_eq!(library.projects[0].last_commit, CommitId(2));
    library.delete_frame(second).ok_or("delete remaining")?;
    library
        .publish(project, Vec::new(), Some(Default::default()))
        .ok_or("files")?;
    assert!(library.projects[0].log.is_empty());
    assert_eq!(library.projects[0].last_commit, CommitId(2));
    library
        .commit(project, vec![make], "again", 4)
        .ok_or("new")?;
    assert_eq!(library.projects[0].log[0].commit, CommitId(3));
    Ok(())
}

#[test]
fn restored_index_dependency_stays_pinned_if_a_new_sibling_shadows_it() -> Result<(), &'static str>
{
    use hoop_core::workspace::Files;
    let mut library = Library::default();
    library.add(Details {
        name: "Shop".into(),
        thread: None,
        created: 1,
        date: String::new(),
    });
    let id = FrameId {
        project: ProjectId(1),
        number: 0,
    };
    let mut files = Files::from([(
        "components/Button/index.tsx".into(),
        "export default () => <button/>".into(),
    )]);
    let edit = Edit::Create {
        name: "Demo".into(),
        bounds: Bounds::new(CanvasPoint { x: 0., y: 0. }, 100., 100.).map_err(|_| "bounds")?,
        content: "import Button from '@/components/Button';export default Button".into(),
    };
    let mut rows = library
        .stage(id.project, vec![edit], "Create", 1)
        .ok_or("stage")?;
    rows[0].meta.dependencies = files.clone();
    library
        .publish(id.project, rows, Some(files.clone()))
        .ok_or("publish")?;
    files.insert(
        "components/Button.tsx".into(),
        "export default () => <input/>".into(),
    );
    library
        .publish(id.project, vec![], Some(files))
        .ok_or("add file")?;
    library
        .use_version(id, Iteration(1), false, 2)
        .map_err(|_| "restore")?;
    assert!(library.projects[0].meta(id).ok_or("frame")?.pinned);
    Ok(())
}
