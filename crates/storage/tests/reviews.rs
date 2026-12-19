use hoop_core::{
    Bounds, CanvasPoint, FrameId, ProjectId, ThreadId,
    library::{Change, Edit, LOCAL_USER, Library},
};
use hoop_storage::{Store, local_project};

#[test]
fn reopening_restores_feedback_and_per_commit_history() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::temp_dir().join(format!(
        "hoop-review-{}-{}.sqlite",
        std::process::id(),
        chrono::Local::now().timestamp_micros()
    ));
    let db = Store::open(&path)?;
    let mut library = db.load()?;
    db.save(library.register("Alma Lind").ok_or("register")?)?;
    db.save(library.add(local_project("Design".into()), ThreadId(1)))?;
    let project = ProjectId(1);
    let id = FrameId { project, number: 0 };
    let point = CanvasPoint { x: 2., y: 3. };
    let bounds = Bounds::new(point, 100., 80.).map_err(|_| "bounds")?;
    let make = Edit::Create {
        name: "First".into(),
        bounds,
        content: "return original".into(),
    };
    db.save(
        library
            .commit(project, vec![make.clone(), make], "initial", 1)
            .ok_or("create")?,
    )?;
    db.save(
        library
            .comment(id, point, Some((5., 10.)), "Padding", 2)
            .ok_or("area")?,
    )?;
    db.save(
        library
            .comment(id, point, None, "Title", 3)
            .ok_or("point")?,
    )?;
    db.save(library.solve(1, true).ok_or("solve")?)?;
    db.save(library.favorite(id, true).ok_or("favorite")?)?;
    let change = Edit::Update {
        id,
        name: Some("New".into()),
        bounds: None,
        content: Some("return updated".into()),
    };
    let resize = Edit::Update {
        id,
        name: None,
        bounds: Some(Bounds::new(point, 200., 40.).map_err(|_| "bounds")?),
        content: None,
    };
    db.save(
        library
            .commit(project, vec![change, resize], "change + resize", 4)
            .ok_or("update")?,
    )?;
    let origin = CanvasPoint { x: -35., y: 100. };
    db.save(library.move_frame(id, origin).ok_or("move")?)?;
    drop(db);
    let db = Store::open(&path)?;
    let mut saved = db.load()?;
    let entry = saved.entry(project).ok_or("entry")?;
    assert_eq!(entry.project.frame_name(id), Some("New"));
    assert_eq!(
        entry.project.frame(id).ok_or("frame")?.bounds.geometry().0,
        origin
    );
    let meta = entry.meta(id).ok_or("meta")?;
    assert_eq!(meta.content, "return updated");
    assert_eq!((meta.created, meta.updated, meta.iteration), (1, 4, 2));
    assert!(meta.favorite);
    assert_eq!(entry.log.len(), 3);
    assert_eq!(entry.log[0].commit, entry.log[1].commit);
    assert_eq!(entry.log[2].commit, 2);
    assert_eq!(entry.log[2].message, "change + resize");
    assert_eq!(
        entry.comments,
        library.entry(project).ok_or("entry")?.comments
    );
    let area = &entry.comments[0];
    assert_eq!(area.author, Some(LOCAL_USER));
    assert!(area.solved);
    assert_eq!(area.point, CanvasPoint { x: 4., y: 1.5 });
    assert_eq!(area.area, Some((10., 5.)));
    assert_eq!(entry.comments[1].area, None);
    db.save(saved.solve(1, false).ok_or("reopen")?)?;
    db.save(saved.delete_comment(2).ok_or("delete")?)?;
    let mut saved = db.load()?;
    let entry = saved.entry(project).ok_or("entry")?;
    assert!(!entry.comments[0].solved);
    assert_eq!(entry.comments.len(), 1);
    assert!(
        matches!(saved.comment(id,point,None,"New note",5),Some(Change::Comment(c)) if c.id == 3)
    );
    drop(db);
    std::fs::remove_file(path)?;
    Ok(())
}

#[test]
fn failed_write_rolls_back_every_frame() -> Result<(), Box<dyn std::error::Error>> {
    let db = Store::open(":memory:")?;
    db.load()?;
    let mut library = Library::default();
    db.save(library.add(local_project("Design".into()), ThreadId(1)))?;
    let make = Edit::Create {
        name: "First".into(),
        bounds: Bounds::new(CanvasPoint { x: 0., y: 0. }, 100., 100.).map_err(|_| "bounds")?,
        content: String::new(),
    };
    let Some(Change::Commit(mut revisions)) =
        library.commit(ProjectId(1), vec![make.clone(), make], "initial", 1)
    else {
        return Err("commit".into());
    };
    // Simulate an out-of-range database key on the last row.
    revisions[1].log.commit = u64::MAX;
    assert!(db.save(Change::Commit(revisions)).is_err());
    let saved = db.load()?;
    let entry = saved.entry(ProjectId(1)).ok_or("entry")?;
    assert!(entry.log.is_empty());
    assert!(entry.project.scene().0.is_empty());
    Ok(())
}
