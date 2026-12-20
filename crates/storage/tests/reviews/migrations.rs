use super::*;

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
