use super::Store;
use chrono::{Datelike, Local, Locale, TimeZone};
use hoop_core::library::{
    Appearance, Change, Comment, Details, Entry, LOCAL_USER, Library, Log, Metadata, Provider,
    Revision, User, UserId,
};
use hoop_core::tabs::{Session, Tab, Tabs};
use hoop_core::{Bounds, Camera, CanvasPoint, Command, FrameId, Project, ProjectId, ThreadId};
use rusqlite::{Error, OptionalExtension, Result, params};
use std::collections::BTreeMap;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

fn read_id(row: &rusqlite::Row<'_>, column: usize) -> Result<u64> {
    let value = row.get::<_, i64>(column)?;
    u64::try_from(value).map_err(|_| Error::IntegralValueOutOfRange(column, value))
}
fn sql_id(id: u64) -> Result<i64> {
    i64::try_from(id).map_err(|e| Error::ToSqlConversionFailure(Box::new(e)))
}

fn locale() -> Locale {
    let name = std::env::var("LC_ALL")
        .ok()
        .filter(|v| !v.is_empty())
        .or_else(|| std::env::var("LC_TIME").ok().filter(|v| !v.is_empty()))
        .or_else(sys_locale::get_locale)
        .unwrap_or_default();
    let tag = name.split('.').next().unwrap_or_default().replace('-', "_");
    tag.parse().unwrap_or(Locale::en_US)
}

pub fn time(created: i64) -> String {
    Local
        .timestamp_opt(created, 0)
        .single()
        .map(|t| t.format("%H:%M").to_string())
        .unwrap_or_default()
}

pub fn date(created: i64) -> String {
    let Some(value) = Local.timestamp_opt(created, 0).single() else {
        return String::new();
    };
    day_label(value.date_naive(), Local::now().year(), locale())
}

fn day_label(day: chrono::NaiveDate, year: i32, locale: Locale) -> String {
    let month = day.format_localized("%b", locale).to_string();
    let mut label = format!(
        "{} {}",
        day.day(),
        month.trim_end_matches('.').to_uppercase()
    );
    if day.year() != year {
        label.push_str(&format!(" {}", day.year()));
    }
    label
}

fn provider_name(p: Provider) -> &'static str {
    match p {
        Provider::Codex => "codex",
        Provider::Claude => "claude",
        Provider::Local => "local",
    }
}

pub fn local_project(name: String) -> Details {
    let created = Local::now().timestamp();
    Details {
        name,
        created,
        date: date(created),
        provider: Provider::Local,
        external_thread: String::new(),
    }
}

/// The second half of a single SQLite snapshot. Only canvas data is
/// installed, so registration, settings and projects added meanwhile survive.
pub struct Canvases(Vec<Canvas>);

struct Canvas {
    project: Project,
    metadata: BTreeMap<FrameId, Metadata>,
    comments: Vec<Comment>,
    log: Vec<Log>,
}

impl Canvases {
    pub fn install(self, library: &mut Library) {
        // Projects are append-only and read in the same order as the index.
        for (entry, canvas) in library.projects.iter_mut().zip(self.0) {
            assert_eq!(entry.project.id(), canvas.project.id());
            entry.project = canvas.project;
            entry.comments = canvas.comments;
            entry.metadata = canvas.metadata;
            entry.log = canvas.log;
        }
    }
}

impl Store {
    pub fn load(&self) -> Result<Library> {
        let mut library = Library::default();
        self.load_staged(|index| library = index)?
            .install(&mut library);
        Ok(library)
    }

    /// Publish the searchable index before reading potentially large designs.
    /// Keep a read transaction open across both phases. Do not edit canvases
    /// or dispatch agent requests until the returned data is installed.
    pub fn load_staged(&self, publish: impl FnOnce(Library)) -> Result<Canvases> {
        self.migrate()?;
        let tx = self.connection.unchecked_transaction()?;
        let library = self.index()?;
        let projects: Vec<_> = library
            .projects
            .iter()
            .map(|e| (e.project.id(), e.project.thread(), e.details.created))
            .collect();
        publish(library);
        let mut canvases = Vec::with_capacity(projects.len());
        for (id, thread, created) in projects {
            canvases.push(self.canvas(id, thread, created)?);
        }
        tx.commit()?;
        Ok(Canvases(canvases))
    }

    fn migrate(&self) -> Result<()> {
        const VERSION: u32 = 2;
        let version = self.schema_version()?;
        match version {
            VERSION => return Ok(()),
            0 | 1 => {}
            _ => return Err(Error::InvalidQuery),
        }
        let tx = self.connection.unchecked_transaction()?;
        if version == 0 {
            Self::migrate_library(&tx)?;
        }
        // The original project-tabs branch wrote these tables before
        // user_version was introduced. Keep any existing session intact.
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS open_tabs(
                position INTEGER PRIMARY KEY, id INTEGER NOT NULL UNIQUE,
                project INTEGER REFERENCES projects(id) ON DELETE SET NULL
            );
            CREATE TABLE IF NOT EXISTS tab_session(
                singleton INTEGER PRIMARY KEY CHECK(singleton=1),
                active INTEGER NOT NULL, last_id INTEGER NOT NULL
            );",
        )?;
        tx.pragma_update(None, "user_version", VERSION)?;
        tx.commit()
    }

    fn migrate_library(tx: &rusqlite::Transaction<'_>) -> Result<()> {
        tx.execute_batch("CREATE TABLE IF NOT EXISTS preferences(singleton INTEGER PRIMARY KEY CHECK(singleton=1), appearance TEXT NOT NULL);
        INSERT OR IGNORE INTO preferences VALUES(1,'system');
        CREATE TABLE IF NOT EXISTS projects(id INTEGER PRIMARY KEY,thread_id INTEGER NOT NULL,name TEXT NOT NULL, provider TEXT NOT NULL, external_thread TEXT NOT NULL,created INTEGER NOT NULL,x REAL NOT NULL DEFAULT 0,y REAL NOT NULL DEFAULT 0,zoom REAL NOT NULL DEFAULT 1);
        CREATE TABLE IF NOT EXISTS frames(project INTEGER REFERENCES projects(id),number INTEGER,x REAL,y REAL,width REAL,height REAL,PRIMARY KEY(project,number));
        CREATE TABLE IF NOT EXISTS comments(id INTEGER PRIMARY KEY,project INTEGER,frame INTEGER,x REAL,y REAL,body TEXT NOT NULL,FOREIGN KEY(project,frame) REFERENCES frames(project,number));")?;
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS users(
            id INTEGER PRIMARY KEY, name TEXT NOT NULL CHECK(length(trim(name)) > 0)
        );",
        )?;
        let has_author: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('comments') WHERE name='author_id')",
            [],
            |r| r.get(0),
        )?;
        if !has_author {
            tx.execute_batch(
                "ALTER TABLE comments ADD COLUMN author_id INTEGER REFERENCES users(id);",
            )?;
        }
        let has_name: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('frames') WHERE name='name')",
            [],
            |r| r.get(0),
        )?;
        if !has_name {
            tx.execute_batch("ALTER TABLE frames ADD COLUMN name TEXT;")?;
        }
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS frame_metadata(
                project INTEGER, frame INTEGER, favorite INTEGER NOT NULL DEFAULT 0,
                created INTEGER, updated INTEGER, iteration INTEGER NOT NULL DEFAULT 0, content TEXT NOT NULL DEFAULT '',
                PRIMARY KEY(project,frame), FOREIGN KEY(project,frame) REFERENCES frames(project,number)
            );
            CREATE TABLE IF NOT EXISTS revisions(
                project INTEGER, batch INTEGER, frame INTEGER, created INTEGER NOT NULL,
                iteration INTEGER NOT NULL, message TEXT NOT NULL,
                PRIMARY KEY(project,batch,frame), FOREIGN KEY(project,frame) REFERENCES frames(project,number)
            );
            CREATE TABLE IF NOT EXISTS comment_info(
                id INTEGER PRIMARY KEY REFERENCES comments(id) ON DELETE CASCADE,
                width REAL, height REAL, created INTEGER, solved INTEGER NOT NULL DEFAULT 0
            );
            CREATE INDEX IF NOT EXISTS comments_by_frame ON comments(project,frame);
            CREATE TABLE IF NOT EXISTS comment_counter(singleton INTEGER PRIMARY KEY CHECK(singleton=1), last_id INTEGER NOT NULL);
            INSERT OR IGNORE INTO comment_counter VALUES(1,0);
            UPDATE comment_counter SET last_id=MAX(last_id,COALESCE((SELECT MAX(id) FROM comments),0));
            CREATE TRIGGER IF NOT EXISTS increment_comments AFTER INSERT ON comments
                BEGIN UPDATE comment_counter SET last_id=MAX(last_id,new.id); END;",
        )?;
        Ok(())
    }

    fn index(&self) -> Result<Library> {
        let db = &self.connection;
        let last_comment = db.query_row("SELECT last_id FROM comment_counter", [], |row| {
            read_id(row, 0)
        })?;
        let users = db
            .prepare("SELECT id,name FROM users")?
            .query_map([], |row| {
                let name: String = row.get(1)?;
                Ok((
                    UserId(read_id(row, 0)?),
                    User::new(&name).ok_or(Error::InvalidQuery)?,
                ))
            })?
            .collect::<Result<BTreeMap<_, _>>>()?;
        let appearance = match db
            .query_row("SELECT appearance FROM preferences", [], |r| {
                r.get::<_, String>(0)
            })?
            .as_str()
        {
            "dark" => Appearance::Dark,
            "light" => Appearance::Light,
            _ => Appearance::System,
        };
        // The welcome screen needs neither time zone nor locale lookup.
        let mut calendar = None;
        let mut statement = db.prepare(
            "SELECT id,thread_id,name,provider,external_thread,created,x,y,zoom
             FROM projects ORDER BY id",
        )?;
        let projects = statement
            .query_map([], |r| {
                let (year, locale) =
                    *calendar.get_or_insert_with(|| (Local::now().year(), locale()));
                let created = r.get(5)?;
                let provider = match r.get::<_, String>(3)?.as_str() {
                    "codex" => Provider::Codex,
                    "claude" => Provider::Claude,
                    _ => Provider::Local,
                };
                let id = ProjectId(read_id(r, 0)?);
                Ok(Entry {
                    log: Vec::new(),
                    metadata: BTreeMap::new(),
                    comments: Vec::new(),
                    project: Project::new(id, ThreadId(read_id(r, 1)?)),
                    details: Details {
                        name: r.get(2)?,
                        provider,
                        external_thread: r.get(4)?,
                        created,
                        date: Local
                            .timestamp_opt(created, 0)
                            .single()
                            .map(|t| day_label(t.date_naive(), year, locale))
                            .unwrap_or_default(),
                    },
                    camera: Camera::new(
                        CanvasPoint {
                            x: r.get(6)?,
                            y: r.get(7)?,
                        },
                        r.get(8)?,
                    )
                    .unwrap_or_default(),
                })
            })?
            .collect::<Result<Vec<_>>>()?;
        Ok(Library {
            tabs: self.load_tabs()?,
            last_comment,
            users,
            projects,
            appearance,
        })
    }

    fn canvas(&self, id: ProjectId, thread: ThreadId, created: i64) -> Result<Canvas> {
        let db = &self.connection;
        let mut project = Project::new(id, thread);
        let mut metadata = BTreeMap::new();
        let mut frames = db.prepare_cached(
            "SELECT f.number,x,y,width,height,name,m.favorite,m.created,m.updated,
                    COALESCE(m.iteration,0),m.content
             FROM frames f LEFT JOIN frame_metadata m ON f.project=m.project AND f.number=m.frame
             WHERE f.project=? ORDER BY f.number",
        )?;
        let mut rows = frames.query([sql_id(id.0)?])?;
        while let Some(row) = rows.next()? {
            let b = Bounds::new(
                CanvasPoint {
                    x: row.get(1)?,
                    y: row.get(2)?,
                },
                row.get(3)?,
                row.get(4)?,
            )
            .map_err(|_| Error::InvalidQuery)?;
            let frame = project
                .execute(Command::Create {
                    bounds: b,
                    name: row.get::<_, Option<String>>(5)?.as_deref(),
                })
                .map_err(|_| Error::InvalidQuery)?;
            metadata.insert(
                frame,
                Metadata {
                    favorite: row.get::<_, Option<bool>>(6)?.unwrap_or_default(),
                    created: row.get::<_, Option<i64>>(7)?.unwrap_or(created),
                    updated: row.get::<_, Option<i64>>(8)?.unwrap_or(created),
                    iteration: read_id(row, 9)?,
                    content: row.get::<_, Option<String>>(10)?.unwrap_or_default(),
                },
            );
            if frame.number != read_id(row, 0)? {
                return Err(Error::InvalidQuery);
            }
        }
        let mut revisions = db.prepare_cached(
            "SELECT batch,frame,created,iteration,message FROM revisions
             WHERE project=? ORDER BY batch,frame",
        )?;
        let log = revisions
            .query_map([sql_id(id.0)?], |row| {
                Ok(Log {
                    commit: read_id(row, 0)?,
                    frame: FrameId {
                        project: id,
                        number: read_id(row, 1)?,
                    },
                    created: row.get(2)?,
                    iteration: read_id(row, 3)?,
                    message: row.get(4)?,
                })
            })?
            .collect::<Result<Vec<_>>>()?;
        let mut notes = db.prepare_cached(
            "SELECT frame,x,y,body,author_id,c.id,width,height,COALESCE(i.created,?1),COALESCE(solved,0)
             FROM comments c LEFT JOIN comment_info i USING(id)
             WHERE project=?2 ORDER BY 9,c.id",
        )?;
        let comments = notes
            .query_map(params![created, sql_id(id.0)?], |row| {
                Ok(Comment {
                    id: read_id(row, 5)?,
                    area: row.get::<_, Option<f64>>(6)?.zip(row.get(7)?),
                    created: row.get(8)?,
                    solved: row.get(9)?,
                    frame: FrameId {
                        project: id,
                        number: read_id(row, 0)?,
                    },
                    point: CanvasPoint {
                        x: row.get(1)?,
                        y: row.get(2)?,
                    },
                    text: row.get(3)?,
                    author: row
                        .get::<_, Option<i64>>(4)?
                        .map(|_| read_id(row, 4).map(UserId))
                        .transpose()?,
                })
            })?
            .collect::<Result<Vec<_>>>()?;
        Ok(Canvas {
            project,
            metadata,
            comments,
            log,
        })
    }

    fn load_tabs(&self) -> Result<Tabs> {
        // Already inside load_staged’s snapshot.
        let db = &self.connection;
        let state = db
            .query_row(
                "SELECT active,last_id FROM tab_session WHERE singleton=1",
                [],
                |row| Ok((read_id(row, 0)?, read_id(row, 1)?)),
            )
            .optional()?;
        let Some((active, last)) = state else {
            return Ok(Tabs::default());
        };
        let slots = db
            .prepare(
                "SELECT t.id,p.id FROM open_tabs t
                      LEFT JOIN projects p ON t.project=p.id ORDER BY t.position",
            )?
            .query_map([], |row| {
                let project = row
                    .get::<_, Option<i64>>(1)?
                    .map(|value| {
                        u64::try_from(value)
                            .map(ProjectId)
                            .map_err(|_| Error::IntegralValueOutOfRange(1, value))
                    })
                    .transpose()?;
                Ok(Tab {
                    id: read_id(row, 0)?,
                    project,
                })
            })?
            .collect::<Result<Vec<_>>>()?;
        Ok(Tabs::restore(Session {
            slots,
            active,
            last,
        }))
    }

    fn save_tabs(&self, session: Session) -> Result<()> {
        let tx = self.connection.unchecked_transaction()?;
        tx.execute("DELETE FROM open_tabs", [])?;
        {
            let mut insert =
                tx.prepare("INSERT INTO open_tabs(position,id,project) VALUES(?,?,?)")?;
            for (position, tab) in session.slots.iter().enumerate() {
                insert.execute(params![
                    sql_id(position as u64)?,
                    sql_id(tab.id)?,
                    tab.project.map(|p| sql_id(p.0)).transpose()?
                ])?;
            }
        }
        tx.execute(
            "INSERT OR REPLACE INTO tab_session(singleton,active,last_id) VALUES(1,?,?)",
            params![sql_id(session.active)?, sql_id(session.last)?],
        )?;
        tx.commit()
    }

    pub fn save(&self, change: Change) -> Result<()> {
        let db = &self.connection;
        let count = match change {
            Change::Tabs(session) => return self.save_tabs(session),
            Change::Comment(c) => {
                let tx = db.unchecked_transaction()?;
                let id = sql_id(c.id)?;
                tx.execute(
                    "INSERT INTO comments(id,project,frame,x,y,body,author_id) VALUES(?,?,?,?,?,?,?)",
                    params![id,sql_id(c.frame.project.0)?,sql_id(c.frame.number)?,c.point.x,c.point.y,c.text,c.author.map(|u|sql_id(u.0)).transpose()?],
                )?;
                tx.execute(
                    "INSERT INTO comment_info(id,width,height,created,solved) VALUES(?,?,?,?,?)",
                    params![id,c.area.map(|a|a.0),c.area.map(|a|a.1),c.created,c.solved],
                )?;
                return tx.commit();
            }
            Change::DeleteComment(id) => db.execute("DELETE FROM comments WHERE id=?", [sql_id(id)?])?,
            Change::Solve(id, solved) => db.execute(
                "INSERT INTO comment_info(id,solved) VALUES(?1,?2) ON CONFLICT(id) DO UPDATE SET solved=?2",
                params![sql_id(id)?,solved],
            )?,
            Change::Move(id,point) => db.execute(
                "UPDATE frames SET x=?,y=? WHERE project=? AND number=?",
                params![point.x,point.y,sql_id(id.project.0)?,sql_id(id.number)?],
            )?,
            Change::Favorite(id,favorite) => db.execute(
                "INSERT INTO frame_metadata(project,frame,favorite) VALUES(?1,?2,?3)
                 ON CONFLICT(project,frame) DO UPDATE SET favorite=?3",
                params![sql_id(id.project.0)?,sql_id(id.number)?,favorite],
            )?,
            Change::Commit(revisions) => {
                let tx = db.unchecked_transaction()?;
                for rev in revisions {
                    write_revision(&tx,rev)?;
                }
                return tx.commit();
            }
            Change::Register(name) => db.execute(
                "INSERT INTO users(id,name) VALUES(?,?)",
                params![sql_id(LOCAL_USER.0)?, name],
            )?,
            Change::FrameCreated(frame, name) => {
                let (point, width, height) = frame.bounds.geometry();
                db.execute("INSERT INTO frames(project,number,x,y,width,height,name) VALUES(?,?,?,?,?,?,?)",
                    params![sql_id(frame.id.project.0)?, sql_id(frame.id.number)?,point.x,point.y,width,height,name])?
            }
            Change::Appearance(a) => {
                let mode = match a {
                    Appearance::Dark => "dark",
                    Appearance::Light => "light",
                    Appearance::System => "system",
                };
                db.execute("UPDATE preferences SET appearance=?", [mode])?
            }
            Change::Link(id, thread, provider, external) => db.execute(
                "UPDATE projects SET thread_id=?, provider=?, external_thread=? WHERE id=?",
                params![sql_id(thread.0)?, provider_name(provider), external, sql_id(id.0)?],
            )?,
            Change::Create(id, thread, d) => {
                let provider = provider_name(d.provider);
                db.execute(
                    "INSERT INTO projects(id,thread_id,name,provider,external_thread,created)
                     VALUES(?,?,?,?,?,?)",
                    params![
                        sql_id(id.0)?,
                        sql_id(thread.0)?,
                        d.name,
                        provider,
                        d.external_thread,
                        d.created
                    ],
                )?
            }
            Change::Camera(id, c) => db.execute(
                "UPDATE projects SET x=?,y=?,zoom=? WHERE id=?",
                params![c.origin().x, c.origin().y, c.scale(), sql_id(id.0)?],
            )?,
        };
        if count != 1 {
            return Err(Error::QueryReturnedNoRows);
        }
        Ok(())
    }

    /// Coalesce each burst, including its final position on disconnect.
    pub fn writer(&self, rx: &Receiver<Change>) -> Result<()> {
        let mut next = None;
        while let Some(mut change) = next.take().or_else(|| rx.recv().ok()) {
            if matches!(change, Change::Camera(..) | Change::Tabs(_)) {
                let until = Instant::now() + Duration::from_millis(80);
                while let Some(remaining) = until.checked_duration_since(Instant::now()) {
                    let Ok(event) = rx.recv_timeout(remaining) else {
                        break;
                    };
                    if matches!((&change,&event),(Change::Camera(id,_),Change::Camera(key,_)) if key==id)
                        || matches!((&change, &event), (Change::Tabs(_), Change::Tabs(_)))
                    {
                        change = event;
                    } else {
                        next = Some(event);
                        break;
                    }
                }
            }
            self.save(change)?;
        }
        Ok(())
    }
}

fn write_revision(tx: &rusqlite::Transaction<'_>, rev: Revision) -> Result<()> {
    let (point, width, height) = rev.frame.bounds.geometry();
    let project = sql_id(rev.frame.id.project.0)?;
    let number = sql_id(rev.frame.id.number)?;
    tx.execute(
        "INSERT INTO frames(project,number,x,y,width,height,name) VALUES(?1,?2,?3,?4,?5,?6,?7)
         ON CONFLICT(project,number) DO UPDATE SET x=?3,y=?4,width=?5,height=?6,name=?7",
        params![project, number, point.x, point.y, width, height, rev.name],
    )?;
    let m = rev.meta;
    tx.execute(
        "INSERT INTO frame_metadata(project,frame,favorite,created,updated,iteration,content)
         VALUES(?1,?2,?3,?4,?5,?6,?7) ON CONFLICT(project,frame)
         DO UPDATE SET favorite=?3,created=?4,updated=?5,iteration=?6,content=?7",
        params![
            project,
            number,
            m.favorite,
            m.created,
            m.updated,
            sql_id(m.iteration)?,
            m.content
        ],
    )?;
    tx.execute(
        "INSERT INTO revisions(project,batch,frame,created,iteration,message) VALUES(?,?,?,?,?,?)",
        params![
            project,
            sql_id(rev.log.commit)?,
            number,
            rev.log.created,
            sql_id(rev.log.iteration)?,
            rev.log.message
        ],
    )?;
    if let Some((sx, sy)) = rev.anchor_scale {
        tx.execute(
            "UPDATE comments SET x=x*?,y=y*? WHERE project=? AND frame=?",
            params![sx, sy, project, number],
        )?;
        tx.execute(
            "UPDATE comment_info SET width=width*?,height=height*?
             WHERE id IN (SELECT id FROM comments WHERE project=? AND frame=?)",
            params![sx, sy, project, number],
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn staged_reopen_is_read_only_and_preserves_early_changes() -> Result<()> {
        let store = Store::open(":memory:")?;
        let mut library = store.load()?;
        store.save(library.add(local_project("Archive".into()), ThreadId(3)))?;
        store.connection.execute_batch(
            "
            INSERT INTO frames(project,number,x,y,width,height) VALUES(1,0,10,20,50,40);
            INSERT INTO comments(id,project,frame,x,y,body) VALUES(9,1,0,6,9,'More padding');
            PRAGMA query_only=ON;",
        )?;
        let mut home = Library::default();
        let canvases = store.load_staged(|index| home = index)?;
        let id = ProjectId(1);
        assert_eq!(home.last_comment, 9);
        let first = home.entry(id).ok_or(Error::InvalidQuery)?;
        assert_eq!(first.details.name, "Archive");
        assert!(first.comments.is_empty() && first.metadata.is_empty());
        home.appearance = Appearance::Dark;
        home.add(local_project("New".into()), ThreadId(0));
        canvases.install(&mut home);
        let first = home.entry(id).ok_or(Error::InvalidQuery)?;
        assert_eq!(first.comments.first().map(|c| c.id), Some(9));
        assert_eq!(first.metadata.len(), 1);
        assert_eq!(home.appearance, Appearance::Dark);
        assert!(home.entry(ProjectId(2)).is_some());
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
        store.save(library.add(local_project("Archive".into()), ThreadId(3)))?;
        store.connection.execute_batch(
            "DROP TABLE open_tabs; DROP TABLE tab_session; PRAGMA user_version=1;",
        )?;
        let upgraded = store.load()?;
        assert_eq!(store.schema_version()?, 2);
        assert_eq!(upgraded.projects[0].details.name, "Archive");
        assert_eq!(upgraded.tabs.active().project, None);
        store.connection.execute_batch("PRAGMA query_only=ON;")?;
        store.load()?;
        Ok(())
    }

    #[test]
    fn tab_snapshot_is_atomic_and_missing_projects_become_blank_tabs() -> Result<()> {
        let store = Store::open(":memory:")?;
        let mut library = store.load()?;
        store.save(library.add(local_project("Ink".into()), ThreadId(1)))?;
        let save = |project| {
            store.save(Change::Tabs(Session {
                slots: vec![
                    Tab {
                        id: 3,
                        project: None,
                    },
                    Tab {
                        id: 7,
                        project: Some(ProjectId(project)),
                    },
                ],
                active: 7,
                last: 8,
            }))
        };
        save(1)?;
        // Upgrade the unversioned project-tabs layout as well.
        store.connection.pragma_update(None, "user_version", 0)?;
        assert_eq!(store.load()?.tabs.active().id, 7);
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
                id: 7,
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
        store.save(library.add(local_project("Legacy".into()), ThreadId(1)))?;
        store.save(library.register(" Alma Lind ").ok_or(Error::InvalidQuery)?)?;
        store.connection.execute_batch(
            "INSERT INTO frames(project,number,x,y,width,height) VALUES(1,0,0,0,32,32);
            INSERT INTO comments VALUES(2,1,0,6,9,'New',1);",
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
    fn links_are_project_specific_and_survive_reopening() -> Result<()> {
        let store = Store::open(":memory:")?;
        let mut lib = store.load()?;
        for name in ["Brand", "Mobile"] {
            store.save(lib.add(local_project(name.into()), ThreadId(0)))?;
        }
        for id in [ProjectId(1), ProjectId(2)] {
            store.save(
                lib.link(id, Provider::Codex, "thread-a")
                    .ok_or(Error::InvalidQuery)?,
            )?;
        }
        let mut saved = store.load()?;
        assert_eq!(
            saved.projects[0].project.thread(),
            saved.projects[1].project.thread()
        );
        assert_ne!(saved.projects[0].project.thread(), ThreadId(0));
        store.save(
            saved
                .link(ProjectId(1), Provider::Local, "")
                .ok_or(Error::InvalidQuery)?,
        )?;
        let saved = store.load()?;
        assert_eq!(saved.projects[0].project.thread(), ThreadId(0));
        assert_eq!(saved.projects[1].details.external_thread, "thread-a");
        assert_eq!(saved.projects[1].details.provider, Provider::Codex);
        Ok(())
    }

    #[test]
    fn named_and_legacy_frames_keep_their_labels_when_reloaded() -> Result<()> {
        let store = Store::open(":memory:")?;
        store.connection.execute_batch("CREATE TABLE frames(project INTEGER,number INTEGER,x REAL,y REAL,width REAL,height REAL,PRIMARY KEY(project,number));
            INSERT INTO frames VALUES(1,0,0,0,320,480);")?;
        let mut library = store.load()?;
        store.save(library.add(local_project("Covers".into()), ThreadId(2)))?;
        let id = FrameId {
            project: ProjectId(1),
            number: 1,
        };
        let bounds = Bounds::new(CanvasPoint { x: 400., y: 0. }, 320., 480.)
            .map_err(|_| Error::InvalidQuery)?;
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
        details.external_thread = "Thread-Key".into();
        details.provider = Provider::Claude;
        store.save(library.add(details, ThreadId(3)))?;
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
            store.save(library.add(local_project(name.into()), ThreadId(3)))?;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let c = Camera::default().pan(120., -20.);
        for event in [
            Change::Camera(ProjectId(1), Camera::default()),
            Change::Camera(ProjectId(1), c),
            Change::Appearance(Appearance::Light),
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
        assert_eq!(saved.appearance, Appearance::Light);
        assert!(std::fs::remove_file(file).is_ok());
        Ok(())
    }
}
