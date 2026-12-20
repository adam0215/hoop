use super::*;
use hoop_core::{
    Bounds, CommentId, ProjectId, TabId,
    library::{Appearance, Change, LOCAL_USER},
    tabs::{Session, Tab},
};
#[test]
fn staged_reopen_is_read_only_and_preserves_early_changes() -> Result<()> {
    let store = Store::open(":memory:")?;
    let mut library = store.load()?;
    store.save(library.add(local_project("Archive".into())))?;
    store.connection.execute_batch(
        "
        INSERT INTO frames(project,number,x,y,width,height) VALUES(1,0,10,20,50,40);
        INSERT INTO comments(id,project,frame,x,y,body) VALUES(9,1,0,6,9,'More padding');
        PRAGMA query_only=ON;",
    )?;
    let mut home = Library::default();
    let canvases = store.load_staged(|index| home = index)?;
    let id = ProjectId(1);
    assert_eq!(home.last_comment, CommentId(9));
    let first = home.entry(id).ok_or(Error::InvalidQuery)?;
    assert_eq!(first.details.name, "Archive");
    assert!(first.comments.is_empty() && first.metadata.is_empty());
    let _ = home.set_appearance(Appearance::Dark);
    home.add(local_project("New".into()));
    canvases.install(&mut home);
    let first = home.entry(id).ok_or(Error::InvalidQuery)?;
    assert_eq!(first.comments.first().map(|c| c.id), Some(CommentId(9)));
    assert_eq!(first.metadata.len(), 1);
    assert_eq!(home.appearance(), Appearance::Dark);
    assert!(home.entry(ProjectId(2)).is_some());
    Ok(())
}

#[test]
fn preview_active_tab_without_reordering_the_index() -> Result<()> {
    let store = Store::open(":memory:")?;
    let mut library = store.load()?;
    store.save(library.register("Alma").ok_or(Error::InvalidQuery)?)?;
    for title in ["Paper", "Ink", "Type"] {
        store.save(library.add(local_project(title.into())))?;
    }
    store.connection.execute_batch(
        "INSERT INTO frames(project,number,x,y,width,height) VALUES(2,0,10,20,50,40)",
    )?;
    let camera = Camera::default().pan(12., -34.);
    store.save(Change::Tabs(Session {
        slots: vec![Tab {
            id: TabId(7),
            project: Some(ProjectId(2)),
            camera,
        }],
        active: TabId(7),
        last: TabId(7),
    }))?;
    let mut restored = None;
    store
        .load_with_previews(
            |index| library = index,
            |project, meta, view| {
                restored = Some((project.id(), meta.len(), view));
            },
        )?
        .install(&mut library);
    assert_eq!(restored, Some((ProjectId(2), 1, camera)));
    assert_eq!(
        library
            .projects
            .iter()
            .map(|e| e.metadata.len())
            .collect::<Vec<_>>(),
        [0, 1, 0]
    );
    Ok(())
}

#[test]
fn month_is_localized_and_year_is_conditional() {
    let day = chrono::NaiveDate::from_ymd_opt(2025, 5, 19);
    assert_eq!(
        day.map(|d| day_label(d, 2025, Locale::sv_SE)),
        Some("19 MAJ".into())
    );
    assert_eq!(
        day.map(|d| day_label(d, 2026, Locale::en_US)),
        Some("19 MAY 2025".into())
    );
}

#[test]
fn fast_start_upgrade_creates_tabs_without_changing_projects() -> Result<()> {
    let store = Store::open(":memory:")?;
    let mut library = store.load()?;
    store.save(library.add(local_project("Archive".into())))?;
    store
        .connection
        .execute_batch("DROP TABLE open_tabs; DROP TABLE tab_session; PRAGMA user_version=1;")?;
    let upgraded = store.load()?;
    assert_eq!(store.schema_version()?, 6);
    assert_eq!(upgraded.projects[0].details.name, "Archive");
    assert_eq!(upgraded.tabs.active().project, None);
    store.connection.execute_batch("PRAGMA query_only=ON;")?;
    store.load()?;
    Ok(())
}

#[test]
fn v3_duplicate_tabs_inherit_then_save_independent_cameras() -> Result<()> {
    use hoop_core::tabs::{Command, HOME_ID};
    let store = Store::open(":memory:")?;
    store.load()?;
    store.connection.execute_batch(
        "DROP TABLE open_tabs;
         CREATE TABLE open_tabs(position INTEGER PRIMARY KEY, id INTEGER NOT NULL UNIQUE,
             project INTEGER REFERENCES projects(id) ON DELETE SET NULL);
         INSERT INTO projects(id,name,created,x,y,zoom) VALUES(1,'Poster',1,20,-40,0.5);
         INSERT INTO open_tabs VALUES(0,7,1),(1,8,1),(2,9,NULL);
         INSERT INTO tab_session VALUES(1,8,9);
         PRAGMA user_version=3;",
    )?;
    let mut library = store.load()?;
    let original = library.projects[0].camera;
    assert_eq!(library.tabs.active().id, TabId(8));
    assert_eq!(library.tabs.slots()[0].camera, original);
    assert_eq!(library.tabs.active().camera, original);
    assert_eq!(library.tabs.slots()[2].camera, Camera::default());
    let next = original.pan(30., 10.);
    store.save(
        library
            .move_camera(ProjectId(1), next)
            .ok_or(Error::InvalidQuery)?,
    )?;
    library
        .apply_tab(Command::Select(HOME_ID))
        .map_err(|_| Error::InvalidQuery)?;
    store.save(Change::Tabs(
        library.tabs.take_update().ok_or(Error::InvalidQuery)?.0,
    ))?;
    let mut restored = store.load()?;
    assert_eq!(restored.tabs.active().id, HOME_ID);
    assert_eq!(restored.tabs.slots()[0].camera, original);
    assert_eq!(restored.tabs.slots()[1].camera, next);
    let tab = restored
        .apply_tab(Command::New(Some(ProjectId(1))))
        .map_err(|_| Error::InvalidQuery)?;
    assert_eq!((tab.id, tab.camera), (TabId(10), next));
    Ok(())
}

#[test]
fn tab_snapshot_is_atomic_and_missing_projects_become_blank_tabs() -> Result<()> {
    let store = Store::open(":memory:")?;
    let mut library = store.load()?;
    store.save(library.add(local_project("Ink".into())))?;
    let save = |project| {
        store.save(Change::Tabs(Session {
            slots: vec![
                Tab {
                    camera: Camera::default(),
                    id: TabId(3),
                    project: None,
                },
                Tab {
                    camera: Camera::default(),
                    id: TabId(7),
                    project: Some(ProjectId(project)),
                },
            ],
            active: TabId(7),
            last: TabId(8),
        }))
    };
    save(1)?;
    // Upgrade the unversioned project-tabs layout as well.
    store.connection.pragma_update(None, "user_version", 0)?;
    assert_eq!(store.load()?.tabs.active().id, TabId(7));
    assert!(save(99).is_err());
    assert_eq!(store.load()?.tabs.active().project, Some(ProjectId(1)));
    store
        .connection
        .execute("DELETE FROM projects WHERE id=1", [])?;
    let tabs = store.load()?.tabs;
    assert_eq!(tabs.slots().len(), 2);
    assert_eq!(
        tabs.active(),
        Tab {
            camera: Camera::default(),
            id: TabId(7),
            project: None
        }
    );
    Ok(())
}

#[test]
fn upgrade_preserves_unattributed_comments_and_resolves_named_authors() -> Result<()> {
    let store = Store::open(":memory:")?;
    store.connection.execute_batch("CREATE TABLE comments(id INTEGER PRIMARY KEY,project INTEGER,frame INTEGER,x REAL,y REAL,body TEXT NOT NULL);
        INSERT INTO comments VALUES(1,1,0,6,9,'Original');")?;
    let mut library = store.load()?;
    store.save(library.add(local_project("Legacy".into())))?;
    store.save(library.register(" Alma Lind ").ok_or(Error::InvalidQuery)?)?;
    store.connection.execute_batch(
        "INSERT INTO frames(project,number,x,y,width,height) VALUES(1,0,0,0,32,32);
        INSERT INTO comments VALUES(2,1,0,6,9,'New',1,0);",
    )?;
    let saved = store.load()?;
    assert_eq!(
        saved.users.get(&LOCAL_USER).map(|u| u.name.as_str()),
        Some("Alma Lind")
    );
    let comments = &saved
        .entry(ProjectId(1))
        .ok_or(Error::InvalidQuery)?
        .comments;
    assert_eq!(comments.first().map(|c| c.author), Some(None));
    assert_eq!(comments.last().map(|c| c.author), Some(Some(LOCAL_USER)));
    Ok(())
}

#[test]
fn v2_uses_external_ids_and_preserves_tabs_and_artwork() -> Result<()> {
    let store = Store::open(":memory:")?;
    store.connection.execute_batch(
        "CREATE TABLE projects(id INTEGER PRIMARY KEY, thread_id INTEGER NOT NULL,
            name TEXT NOT NULL, provider TEXT NOT NULL, external_thread TEXT NOT NULL,
            created INTEGER NOT NULL, x REAL DEFAULT 0, y REAL DEFAULT 0, zoom REAL DEFAULT 1);
         INSERT INTO projects VALUES
            (1, 7, 'Poster', 'codex', '001-Exact', 1, 20, -40, 0.5),
            (2, 7, 'Cover', 'claude', '001-Exact', 1, 0, 0, 1),
            (3, 3, 'Manual', 'local', '', 1, 0, 0, 1);",
    )?;
    let tx = store.connection.unchecked_transaction()?;
    Store::migrate_library(&tx)?;
    tx.execute_batch(
        "CREATE TABLE open_tabs(position INTEGER PRIMARY KEY, id INTEGER NOT NULL UNIQUE,
            project INTEGER REFERENCES projects(id) ON DELETE SET NULL);
         CREATE TABLE tab_session(singleton INTEGER PRIMARY KEY, active INTEGER, last_id INTEGER);
         INSERT INTO open_tabs VALUES(0, 1, 1);
         INSERT INTO tab_session VALUES(1,1,1);
         INSERT INTO frames VALUES(1,0,10,20,800,1120,'Poster');
         PRAGMA user_version=2;",
    )?;
    tx.commit()?;
    for _ in 0..2 {
        let library = store.load()?;
        assert_eq!(store.schema_version()?, 6);
        assert_eq!(library.tabs.active().project, Some(ProjectId(1)));
        let poster = &library.projects[0];
        assert_eq!(poster.camera.scale(), 0.5);
        assert_eq!(library.tabs.active().camera, poster.camera);
        assert_eq!(poster.project.scene().0.len(), 1);
        assert_eq!(
            poster.details.thread,
            ThreadRef::new(Provider::Codex, "001-Exact")
        );
        assert_eq!(
            library.projects[1].details.thread,
            ThreadRef::new(Provider::ClaudeCode, "001-Exact")
        );
        assert_eq!(library.projects[2].details.thread, None);
    }
    Ok(())
}

#[test]
fn links_are_project_specific_and_survive_reopening() -> Result<()> {
    let store = Store::open(":memory:")?;
    let mut lib = store.load()?;
    for name in ["Brand", "Mobile"] {
        store.save(lib.add(local_project(name.into())))?;
    }
    let thread = ThreadRef::new(Provider::Codex, "thread-a").ok_or(Error::InvalidQuery)?;
    for id in [ProjectId(1), ProjectId(2)] {
        store.save(
            lib.link(id, Some(thread.clone()))
                .ok_or(Error::InvalidQuery)?,
        )?;
    }
    let mut saved = store.load()?;
    assert!(
        saved
            .projects
            .iter()
            .all(|e| e.details.thread.as_ref() == Some(&thread))
    );
    store.save(saved.link(ProjectId(1), None).ok_or(Error::InvalidQuery)?)?;
    let saved = store.load()?;
    assert_eq!(saved.projects[0].details.thread, None);
    assert_eq!(saved.projects[1].details.thread.as_ref(), Some(&thread));
    Ok(())
}

#[test]
fn named_and_legacy_frames_keep_their_labels_when_reloaded() -> Result<()> {
    let store = Store::open(":memory:")?;
    store.connection.execute_batch("CREATE TABLE frames(project INTEGER,number INTEGER,x REAL,y REAL,width REAL,height REAL,PRIMARY KEY(project,number));
        INSERT INTO frames VALUES(1,0,0,0,320,480);")?;
    let mut library = store.load()?;
    store.save(library.add(local_project("Covers".into())))?;
    let id = FrameId {
        project: ProjectId(1),
        number: 1,
    };
    let bounds =
        Bounds::new(CanvasPoint { x: 400., y: 0. }, 320., 480.).map_err(|_| Error::InvalidQuery)?;
    store.save(Change::FrameCreated(
        hoop_core::Frame { id, bounds },
        "Full-bleed cover".into(),
    ))?;
    let saved = store.load()?;
    let project = &saved.entry(id.project).ok_or(Error::InvalidQuery)?.project;
    assert_eq!(
        project.frame_name(FrameId { number: 0, ..id }),
        Some("Variant 1")
    );
    assert_eq!(project.frame_name(id), Some("Full-bleed cover"));
    assert_eq!(project.frame(id).map(|f| f.bounds), Some(bounds));
    Ok(())
}

#[test]
fn comments_and_hidden_thread_keys_load_together() -> Result<()> {
    let store = Store::open(":memory:")?;
    let mut library = store.load()?;
    let mut details = local_project("Archive".into());
    details.thread = ThreadRef::new(Provider::ClaudeCode, "Thread-Key");
    store.save(library.add(details))?;
    store.connection.execute_batch(
        "INSERT INTO frames(project,number,x,y,width,height) VALUES(1,0,10,20,50,40);
        INSERT INTO comments(id,project,frame,x,y,body) VALUES(1,1,0,6,9,'More padding');",
    )?;
    let saved = store.load()?;
    let found = saved.search("THREAD-key", hoop_core::library::Sort::Name);
    assert_eq!(
        found
            .first()
            .and_then(|e| e.comments.first())
            .map(|c| c.text.as_str()),
        Some("More padding")
    );
    Ok(())
}

#[test]
fn reopen_keeps_distinct_cameras_and_theme() -> Result<()> {
    let file = std::env::temp_dir().join(format!(
        "hoop-test-{}-{}.sqlite",
        std::process::id(),
        Local::now().timestamp_micros()
    ));
    let store = Store::open(&file)?;
    let mut library = store.load()?;
    for name in ["First", "Second"] {
        store.save(library.add(local_project(name.into())))?;
    }
    let (tx, rx) = std::sync::mpsc::channel();
    let c = Camera::default().pan(120., -20.);
    for event in [
        Change::Camera(ProjectId(1), Camera::default()),
        Change::Camera(ProjectId(1), c),
        library.set_appearance(Appearance::Light),
    ] {
        assert!(tx.send(event).is_ok());
    }
    drop(tx);
    store.writer(&rx)?;
    drop(store);
    let saved = Store::open(&file)?.load()?;
    assert_eq!(saved.entry(ProjectId(1)).map(|e| e.camera), Some(c));
    assert_eq!(
        saved.entry(ProjectId(2)).map(|e| e.camera),
        Some(Camera::default())
    );
    assert_eq!(saved.appearance(), Appearance::Light);
    assert!(std::fs::remove_file(file).is_ok());
    Ok(())
}

#[test]
fn incomplete_reflow_rolls_back_geometry_breakpoints_and_annotations() -> Result<()> {
    use hoop_core::Frame;

    let store = Store::open(":memory:")?;
    store.load()?;
    store.connection.execute_batch(
        "INSERT INTO projects(id,name,created) VALUES(1,'First',1),(2,'Second',1);
         INSERT INTO frames(project,number,x,y,width,height)
             VALUES(1,0,0,0,100,80),(1,1,120,0,100,80),(2,1,120,0,100,80);
         INSERT INTO comments(id,project,frame,x,y,body) VALUES(1,1,0,5,7,'Note');",
    )?;
    let before = store.load()?;
    let entry = &before.projects[0];
    let id = FrameId {
        project: ProjectId(1),
        number: 0,
    };
    let resized = Frame {
        id,
        bounds: Bounds::new(CanvasPoint { x: 0., y: 0. }, 200., 80.)
            .map_err(|_| Error::InvalidQuery)?,
    };
    let neighbor = |project, number| Frame {
        id: FrameId {
            project: ProjectId(project),
            number,
        },
        ..resized
    };

    for updates in [
        vec![resized, neighbor(2, 1)],
        vec![resized, neighbor(1, 9)],
        vec![neighbor(1, 1)],
        vec![resized, resized],
    ] {
        assert!(
            store
                .save(Change::Layout(id, vec![100, 200], updates))
                .is_err()
        );
    }
    let after = store.load()?;
    let restored = &after.projects[0];
    assert_eq!(restored.project.scene().0, entry.project.scene().0);
    assert_eq!(restored.metadata, entry.metadata);
    assert_eq!(restored.comments, entry.comments);
    Ok(())
}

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
    use hoop_core::library::Edit;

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
    revisions[0].log.iteration = hoop_core::Iteration(1);
    assert!(store.save(Change::Commit(revisions)).is_err());

    let saved = store.load()?;
    assert_eq!(saved.projects[0].project.frame_name(id), Some("Original"));
    assert_eq!(saved.projects[0].log.len(), 1);
    assert_eq!(saved.projects[0].last_commit, hoop_core::CommitId(1));
    Ok(())
}
