use hoop_core::{
    Bounds, CanvasPoint, CommentId, CommitId, FrameId, FramePoint, Iteration, ProjectId,
    library::{Change, Edit, LOCAL_USER},
    workspace::Files,
};
use hoop_storage::{Store, local_project};
use std::{
    fs,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

struct Database(PathBuf);

impl Database {
    fn new() -> std::io::Result<Self> {
        static NEXT: AtomicUsize = AtomicUsize::new(0);

        let dir = std::env::temp_dir().join(format!(
            "hoop-review-{}-{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir)?;
        Ok(Self(dir.join("library.sqlite")))
    }
}

impl Drop for Database {
    fn drop(&mut self) {
        if let Some(dir) = self.0.parent() {
            let _ = fs::remove_dir_all(dir);
        }
    }
}

#[test]
fn reopening_restores_feedback_and_per_commit_history() -> Result<(), Box<dyn std::error::Error>> {
    let path = Database::new()?;
    let db = Store::open(&path.0)?;
    let mut library = db.load()?;
    db.save(library.register("Alma Lind").ok_or("register")?)?;
    db.save(library.add(local_project("Design".into())))?;
    let project = ProjectId(1);
    let id = FrameId { project, number: 0 };
    let base = CanvasPoint { x: 2., y: 3. };
    let point = FramePoint { x: 2., y: 3. };
    let bounds = Bounds::new(base, 100., 80.).map_err(|_| "bounds")?;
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
    db.save(library.solve(CommentId(1), true).ok_or("solve")?)?;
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
        bounds: Some(Bounds::new(base, 200., 40.).map_err(|_| "bounds")?),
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
    let db = Store::open(&path.0)?;
    let mut saved = db.load()?;
    let entry = saved.entry(project).ok_or("entry")?;
    assert_eq!(entry.project.frame_name(id), Some("New"));
    assert_eq!(
        entry.project.frame(id).ok_or("frame")?.bounds.geometry().0,
        origin
    );
    let meta = entry.meta(id).ok_or("meta")?;
    assert_eq!(&*meta.content, "return updated");
    assert_eq!(
        (meta.created, meta.updated, meta.iteration),
        (1, 4, Iteration(2))
    );
    assert!(meta.favorite);
    assert_eq!(entry.log.len(), 3);
    assert_eq!(entry.log[0].commit, entry.log[1].commit);
    assert_eq!(entry.log[2].commit, CommitId(2));
    assert_eq!(entry.log[2].message, "change + resize");
    assert_eq!(
        entry.comments,
        library.entry(project).ok_or("entry")?.comments
    );
    let area = &entry.comments[0];
    assert_eq!(area.author, Some(LOCAL_USER));
    assert!(area.solved);
    assert_eq!(area.point, FramePoint { x: 4., y: 1.5 });
    assert_eq!(area.area, Some((10., 5.)));
    assert_eq!(entry.comments[1].area, None);
    db.save(saved.solve(CommentId(1), false).ok_or("reopen")?)?;
    db.save(saved.delete_comment(CommentId(2)).ok_or("delete")?)?;
    let mut saved = db.load()?;
    let entry = saved.entry(project).ok_or("entry")?;
    assert!(!entry.comments[0].solved);
    assert_eq!(entry.comments.len(), 1);
    assert!(
        matches!(saved.comment(id,point,None,"New note",5),Some(Change::Comment(c)) if c.id == CommentId(3))
    );
    drop(db);
    assert_eq!(saved.projects[0].log, library.projects[0].log);
    Ok(())
}

#[test]
fn failed_write_rolls_back_manifest_and_every_frame() -> Result<(), Box<dyn std::error::Error>> {
    let path = Database::new()?;
    let db = Store::open(&path.0)?;
    let mut library = db.load()?;
    let files = Files::from([("DESIGN.md".into(), "Before".into())]);
    for id in [ProjectId(1), ProjectId(2)] {
        db.save(library.add(local_project("Design".into())))?;
        db.save(
            library
                .publish(id, Vec::new(), Some(files.clone()))
                .ok_or("files")?,
        )?;
    }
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
    revisions[1].log.commit = CommitId(u64::MAX);
    assert!(
        db.save(Change::Workspace(ProjectId(1), Files::new(), revisions))
            .is_err()
    );
    drop(db);
    let saved = Store::open(&path.0)?.load()?;
    let entry = saved.entry(ProjectId(1)).ok_or("entry")?;
    assert_eq!(entry.files, files);
    assert!(Arc::ptr_eq(
        &entry.files["DESIGN.md"],
        &saved.projects[1].files["DESIGN.md"]
    ));
    assert_eq!(entry.last_commit, CommitId(0));
    assert!(entry.log.is_empty());
    assert!(entry.project.scene().0.is_empty());
    Ok(())
}

#[test]
fn blob_snapshots_layout_and_sparse_ids_survive_restart() -> Result<(), Box<dyn std::error::Error>>
{
    let path = Database::new()?;
    let db = Store::open(&path.0)?;
    let mut lib = db.load()?;
    let project = ProjectId(1);
    let id = FrameId { project, number: 0 };
    db.save(lib.register("Reviewer").ok_or("register")?)?;
    db.save(lib.add(local_project("Design".into())))?;
    let make = |x| Edit::Create {
        name: "Cart".into(),
        bounds: Bounds::new(CanvasPoint { x, y: 0. }, 300., 500.)
            .unwrap_or_else(|_| unreachable!()),
        content: "export default ()=> <button>Buy</button>".into(),
    };
    let mut rows = lib
        .stage(project, vec![make(10.), make(350.)], "v1", 1)
        .ok_or("create")?;
    let files = Files::from([("tokens/brand.tsx".into(), "export const ink='blue'".into())]);
    for row in &mut rows {
        row.meta.dependencies = files.clone();
    }
    db.save(
        lib.publish(project, rows, Some(files.clone()))
            .ok_or("publish")?,
    )?;
    db.save(
        lib.comment(id, FramePoint { x: 10., y: 18. }, None, "Check radius", 1)
            .ok_or("comment")?,
    )?;
    db.save(
        lib.breakpoint(id, Some(vec![300, 700]), Some(700))
            .ok_or("wide")?,
    )?;
    drop(db);
    let db = Store::open(&path.0)?;
    let mut restored = db.load()?;
    let entry = restored.entry(project).ok_or("entry")?;
    assert_eq!(entry.metadata, lib.projects[0].metadata);
    assert_eq!(entry.log, lib.projects[0].log);
    assert_eq!(entry.comments, lib.projects[0].comments);
    for meta in entry.metadata.values() {
        assert!(Arc::ptr_eq(
            &meta.dependencies["tokens/brand.tsx"],
            &entry.files["tokens/brand.tsx"]
        ));
    }
    assert_eq!(entry.project.scene().0[1].bounds.geometry().0.x, 750.);
    assert_eq!(entry.comments[0].iteration, Iteration(1));
    assert_eq!(entry.files, files);
    assert_eq!(
        entry
            .version(id, Iteration(1))
            .ok_or("v1")?
            .meta
            .dependencies,
        files
    );
    db.save(restored.breakpoint(id, None, Some(300)).ok_or("compact")?)?;
    assert_eq!(
        restored.projects[0].project.scene().0[1]
            .bounds
            .geometry()
            .0
            .x,
        350.
    );
    let changed = Files::from([("tokens/brand.tsx".into(), "export const ink='red'".into())]);
    db.save(
        restored
            .publish(project, Vec::new(), Some(changed.clone()))
            .ok_or("files")?,
    )?;
    db.save(
        restored
            .use_version(id, Iteration(1), true, 2)
            .map_err(|_| "duplicate")?,
    )?;
    db.save(
        restored
            .use_version(id, Iteration(1), false, 3)
            .map_err(|_| "restore")?,
    )?;
    assert_eq!(
        restored.projects[0].meta(id).ok_or("frame")?.iteration,
        Iteration(2)
    );
    drop(db);
    let db = Store::open(&path.0)?;
    let mut reopened = db.load()?;
    let entry = reopened.entry(project).ok_or("entry")?;
    assert_eq!(entry.files, changed);
    assert_eq!(entry.log, restored.projects[0].log);
    assert_eq!(entry.comments, restored.projects[0].comments);
    assert!(entry.metadata[&id].pinned);
    assert_eq!(entry.metadata[&id].dependencies, files);
    db.save(reopened.delete_frame(id).ok_or("remove")?)?;
    let last = FrameId { number: 2, ..id };
    assert_eq!(
        restored.projects[0].meta(last).ok_or("copy")?.iteration,
        Iteration(1)
    );
    db.save(reopened.delete_frame(last).ok_or("remove last")?)?;
    drop(db);
    let db = Store::open(&path.0)?;
    let mut after = db.load()?;
    assert_eq!(after.projects[0].project.next_number(), 3);
    assert_eq!(after.projects[0].last_commit, CommitId(3));
    assert_eq!(after.projects[0].project.scene().0[0].id.number, 1);
    assert!(after.projects[0].comments.is_empty());
    db.save(
        after
            .commit(project, vec![make(10.)], "new", 5)
            .ok_or("new")?,
    )?;
    drop(db);
    let saved = Store::open(&path.0)?.load()?;
    assert_eq!(saved.projects[0].project.scene().0[1].id.number, 3);
    assert_eq!(saved.projects[0].log, after.projects[0].log);
    assert_eq!(saved.projects[0].last_commit, CommitId(4));
    assert_eq!(
        saved.projects[0].log.last().ok_or("commit")?.commit,
        CommitId(4)
    );
    Ok(())
}

fn digest(data: &str) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(data))
}

#[test]
fn v4_archives_exact_source_or_rolls_back() -> Result<(), Box<dyn std::error::Error>> {
    use rusqlite::Connection;
    let path = Database::new()?;
    let original = " \r\n<svg><text>旧 · café</text></svg>\r\n\0 ";
    let sql = Connection::open(&path.0)?;
    sql.execute_batch(
        "PRAGMA user_version=4;
        CREATE TABLE preferences(singleton INTEGER PRIMARY KEY,appearance TEXT);
        INSERT INTO preferences VALUES(1,'dark');
        CREATE TABLE users(id INTEGER PRIMARY KEY,name TEXT);
        CREATE TABLE projects(id INTEGER PRIMARY KEY,name TEXT,provider TEXT,thread_id TEXT,created INTEGER,x REAL,y REAL,zoom REAL);
        INSERT INTO projects VALUES(3,'Legacy',NULL,NULL,1,0,0,1);
        CREATE TABLE frames(project INTEGER,number INTEGER,x REAL,y REAL,width REAL,height REAL,name TEXT,PRIMARY KEY(project,number));
        INSERT INTO frames VALUES(3,42,1,2,300,400,'Cover');
        CREATE TABLE frame_metadata(project INTEGER,frame INTEGER,favorite INTEGER,created INTEGER,updated INTEGER,iteration INTEGER,content TEXT,PRIMARY KEY(project,frame));
        CREATE TABLE revisions(project INTEGER,batch INTEGER,frame INTEGER,created INTEGER,iteration INTEGER,message TEXT,PRIMARY KEY(project,batch,frame));
        INSERT INTO revisions VALUES(3,9,42,7,5,'previous');
        CREATE TABLE comments(id INTEGER PRIMARY KEY,project INTEGER,frame INTEGER,x REAL,y REAL,body TEXT,author_id INTEGER);
        INSERT INTO comments VALUES(8,3,42,10,20,'Original',NULL);
        CREATE TABLE comment_info(id INTEGER PRIMARY KEY,width REAL,height REAL,created INTEGER,solved INTEGER);
        CREATE TABLE comment_counter(singleton INTEGER PRIMARY KEY,last_id INTEGER);
        INSERT INTO comment_counter VALUES(1,8);",
    )?;
    sql.execute(
        "INSERT INTO frame_metadata VALUES(3,42,1,1,7,5,?)",
        [original],
    )?;
    drop(sql);

    // A corrupt pre-existing object must never be accepted as evidence that
    // the only copy in SQLite is safe to drop.
    let root = path.0.with_extension("blobs");
    fs::create_dir(&root)?;
    let blob = root.join(digest(original));
    fs::write(&blob, "damaged")?;
    assert!(Store::open(&path.0)?.load().is_err());
    let sql = Connection::open(&path.0)?;
    assert_eq!(
        sql.query_row("PRAGMA user_version", [], |r| r.get::<_, u32>(0))?,
        4
    );
    assert_eq!(
        sql.query_row("SELECT content FROM frame_metadata", [], |r| r
            .get::<_, String>(0))?,
        original
    );
    assert_eq!(fs::read_to_string(&blob)?, "damaged");
    drop(sql);
    fs::remove_file(&blob)?;

    let project = ProjectId(3);
    let id = FrameId {
        project,
        number: 42,
    };
    for _ in 0..2 {
        let db = Store::open(&path.0)?;
        let lib = db.load()?;
        assert_eq!(db.schema_version()?, 6);
        let entry = lib.entry(project).ok_or("missing project")?;
        assert_eq!(entry.project.next_number(), 43);
        assert_eq!(entry.last_commit, CommitId(9));
        assert!(entry.metadata[&id].favorite);
        assert!(entry.metadata[&id].content.starts_with("export default"));
        assert!(!entry.metadata[&id].content.contains("<svg"));
        assert_eq!(entry.comments[0].iteration, Iteration(5));
        assert_eq!(entry.log[0].message, "previous");
        assert!(entry.log[0].snapshot.is_none());
        assert_eq!(&*entry.files["legacy/42.txt"], original);
        assert_eq!(fs::read(&blob)?, original.as_bytes());
    }
    let sql = Connection::open(&path.0)?;
    assert!(sql.prepare("SELECT content FROM frame_metadata").is_err());
    assert_eq!(
        sql.query_row("SELECT blob FROM archived_sources", [], |r| r
            .get::<_, String>(0))?,
        digest(original)
    );
    drop(sql);

    let db = Store::open(&path.0)?;
    let mut lib = db.load()?;
    let mut files = lib.projects[0].files.clone();
    files.insert("DESIGN.md".into(), "Cover".into());
    db.save(
        lib.publish(project, Vec::new(), Some(files))
            .ok_or("publish")?,
    )?;
    let edit = Edit::Update {
        id,
        name: None,
        bounds: None,
        content: Some(String::new()),
    };
    db.save(lib.commit(project, vec![edit], "clear", 8).ok_or("clear")?)?;
    drop(db);
    let db = Store::open(&path.0)?;
    let mut lib = db.load()?;
    assert!(lib.projects[0].metadata[&id].content.is_empty());
    assert_eq!(&*lib.projects[0].files["legacy/42.txt"], original);
    db.save(lib.delete_frame(id).ok_or("delete placeholder")?)?;
    drop(db);
    let saved = Store::open(&path.0)?.load()?;
    let entry = &saved.projects[0];
    assert!(entry.project.frame(id).is_none());
    assert_eq!(entry.project.next_number(), 43);
    assert_eq!(&*entry.files["legacy/42.txt"], original);
    assert_eq!(&*entry.files["DESIGN.md"], "Cover");
    Ok(())
}

#[test]
fn module_publication_is_immutable_and_confined() -> Result<(), Box<dyn std::error::Error>> {
    let path = Database::new()?;
    let root = path.0.with_extension("blobs");
    let source = "export const tone = 'teal'";
    let blob = root.join(digest(source));
    let project = ProjectId(1);
    let db = Store::open(&path.0)?;
    let mut lib = db.load()?;
    db.save(lib.add(local_project("Design".into())))?;
    let save = |name: &str| {
        db.save(Change::Workspace(
            project,
            Files::from([(name.into(), source.into())]),
            Vec::new(),
        ))
    };
    for invalid in [
        "../bad",
        "/absolute",
        "a/../b",
        "a//b",
        "a/./b",
        "a\\b",
        "C:/bad",
        "a\0b",
    ] {
        assert!(save(invalid).is_err());
    }
    save("tokens/theme.tsx")?;
    let marker = std::time::UNIX_EPOCH + std::time::Duration::from_secs(3600);
    fs::File::options()
        .write(true)
        .open(&blob)?
        .set_modified(marker)?;
    save("tokens/other.tsx")?;
    assert_eq!(fs::metadata(&blob)?.modified()?, marker);
    assert_eq!(fs::read_dir(&root)?.count(), 3); // one source and two manifests
    drop(db);

    let sql = rusqlite::Connection::open(&path.0)?;
    let manifest: String = sql.query_row("SELECT files FROM projects", [], |r| r.get(0))?;
    assert_eq!(
        fs::read_to_string(root.join(manifest))?,
        format!(r#"{{"tokens/other.tsx":"{}"}}"#, digest(source))
    );
    let invalid = format!(r#"{{"../outside":"{}"}}"#, digest(source));
    fs::write(root.join(digest(&invalid)), &invalid)?;
    sql.execute("UPDATE projects SET files=?", [digest(&invalid)])?;
    drop(sql);
    assert!(Store::open(&path.0)?.load().is_err());
    Ok(())
}

#[cfg(unix)]
#[test]
fn symlinked_objects_and_directories_are_rejected() -> Result<(), Box<dyn std::error::Error>> {
    use std::os::unix::fs::symlink;
    let path = Database::new()?;
    let root = path.0.with_extension("blobs");
    let contents = "export default 1";
    let db = Store::open(&path.0)?;
    let mut lib = db.load()?;
    db.save(lib.add(local_project("Design".into())))?;
    let save = || {
        Change::Workspace(
            ProjectId(1),
            Files::from([("modules/a.tsx".into(), contents.into())]),
            Vec::new(),
        )
    };
    db.save(save())?;
    drop(db);
    let blob = root.join(digest(contents));
    let outside = path.0.with_extension("outside");
    fs::rename(&blob, &outside)?;
    symlink(&outside, &blob)?;
    let db = Store::open(&path.0)?;
    assert!(db.load().is_err());
    assert!(db.save(save()).is_err());
    drop(db);
    fs::remove_file(&blob)?;
    fs::rename(&outside, &blob)?;
    fs::rename(&root, &outside)?;
    symlink(&outside, &root)?;
    let db = Store::open(&path.0)?;
    assert!(db.load().is_err());
    assert!(db.save(save()).is_err());
    Ok(())
}

#[test]
fn v5_seeds_project_counters_and_keeps_them_after_deleting_all_history()
-> Result<(), Box<dyn std::error::Error>> {
    let path = Database::new()?;
    let db = Store::open(&path.0)?;
    let mut lib = db.load()?;
    let make = Edit::Create {
        name: "Sample".into(),
        bounds: Bounds::new(CanvasPoint { x: 0., y: 0. }, 100., 80.).map_err(|_| "bounds")?,
        content: "export default () => null".into(),
    };
    for project in [ProjectId(1), ProjectId(2)] {
        db.save(lib.add(local_project("Design".into())))?;
        db.save(
            lib.commit(project, vec![make.clone()], "initial", 1)
                .ok_or("create")?,
        )?;
    }
    drop(db);

    // Reproduce v5 with sparse, project-local commit numbers and real blobs.
    let sql = rusqlite::Connection::open(&path.0)?;
    sql.execute_batch(
        "ALTER TABLE projects DROP COLUMN last_commit;
         UPDATE revisions SET batch=17 WHERE project=1;
         PRAGMA user_version=5;",
    )?;
    drop(sql);
    let db = Store::open(&path.0)?;
    let mut lib = db.load()?;
    assert_eq!(db.schema_version()?, 6);
    assert_eq!(lib.projects[0].last_commit, CommitId(17));
    assert_eq!(lib.projects[1].last_commit, CommitId(1));
    let project = ProjectId(1);
    db.save(
        lib.delete_frame(FrameId { project, number: 0 })
            .ok_or("delete")?,
    )?;
    db.save(
        lib.publish(project, Vec::new(), Some(Files::new()))
            .ok_or("files")?,
    )?;
    drop(db);

    let db = Store::open(&path.0)?;
    let mut lib = db.load()?;
    assert!(lib.projects[0].log.is_empty());
    assert_eq!(lib.projects[0].last_commit, CommitId(17));
    let rows = lib
        .stage(project, vec![make.clone(), make], "new", 2)
        .ok_or("stage")?;
    db.save(
        lib.publish(project, rows, Some(Files::new()))
            .ok_or("publish")?,
    )?;
    drop(db);
    let saved = Store::open(&path.0)?.load()?;
    assert_eq!(saved.projects[0].last_commit, CommitId(18));
    assert_eq!(saved.projects[0].log.len(), 2);
    assert!(
        saved.projects[0]
            .log
            .iter()
            .all(|row| row.commit == CommitId(18))
    );
    assert_eq!(saved.projects[1].last_commit, CommitId(1));
    Ok(())
}
