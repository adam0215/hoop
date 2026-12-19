use super::Store;
use chrono::{Datelike, Local, Locale, TimeZone};
use hoop_core::library::{
    Appearance, Change, Comment, Details, Entry, LOCAL_USER, Library, Provider, User, UserId,
};
use hoop_core::{Bounds, Camera, CanvasPoint, Command, FrameId, Project, ProjectId, ThreadId};
use rusqlite::{Error, Result, params};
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

impl Store {
    pub fn load(&self) -> Result<Library> {
        let db = &self.connection;
        db.execute_batch("CREATE TABLE IF NOT EXISTS preferences(singleton INTEGER PRIMARY KEY CHECK(singleton=1), appearance TEXT NOT NULL);
        INSERT OR IGNORE INTO preferences VALUES(1,'system');
        CREATE TABLE IF NOT EXISTS projects(id INTEGER PRIMARY KEY,thread_id INTEGER NOT NULL,name TEXT NOT NULL, provider TEXT NOT NULL, external_thread TEXT NOT NULL,created INTEGER NOT NULL,x REAL NOT NULL DEFAULT 0,y REAL NOT NULL DEFAULT 0,zoom REAL NOT NULL DEFAULT 1);
        CREATE TABLE IF NOT EXISTS frames(project INTEGER REFERENCES projects(id),number INTEGER,x REAL,y REAL,width REAL,height REAL,PRIMARY KEY(project,number));
        CREATE TABLE IF NOT EXISTS comments(id INTEGER PRIMARY KEY,project INTEGER,frame INTEGER,x REAL,y REAL,body TEXT NOT NULL,FOREIGN KEY(project,frame) REFERENCES frames(project,number));")?;
        let tx = db.unchecked_transaction()?;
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
        tx.commit()?;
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
        let mut statement=db.prepare("SELECT id,thread_id,name,provider,external_thread,created,x,y,zoom FROM projects ORDER BY id")?;
        let projects = statement
            .query_map([], |r| {
                let created = r.get(5)?;
                let provider = match r.get::<_, String>(3)?.as_str() {
                    "codex" => Provider::Codex,
                    "claude" => Provider::Claude,
                    _ => Provider::Local,
                };
                let id = ProjectId(read_id(r, 0)?);
                let mut project = Project::new(id, ThreadId(read_id(r, 1)?));
                let mut frames = db.prepare_cached(
                    "SELECT number,x,y,width,height,name FROM frames WHERE project=? ORDER BY number",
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
                        .execute(Command::Create { bounds: b, name: row.get::<_,Option<String>>(5)?.as_deref() })
                        .map_err(|_| Error::InvalidQuery)?;
                    if frame.number != read_id(row, 0)? {
                        return Err(Error::InvalidQuery);
                    }
                }
                let mut notes = db.prepare_cached(
                    "SELECT frame,x,y,body,author_id FROM comments WHERE project=? ORDER BY id",
                )?;
                let comments = notes
                    .query_map([sql_id(id.0)?], |row| {
                        Ok(Comment {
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
                Ok(Entry {
                    project,
                    comments,
                    details: Details {
                        name: r.get(2)?,
                        provider,
                        external_thread: r.get(4)?,
                        created,
                        date: date(created),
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
            users,
            projects,
            appearance,
        })
    }

    pub fn save(&self, change: Change) -> Result<()> {
        let db = &self.connection;
        let count = match change {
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
            Change::Create(id, thread, d) => {
                let provider = match d.provider {
                    Provider::Codex => "codex",
                    Provider::Claude => "claude",
                    Provider::Local => "local",
                };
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
    pub fn writer(self, rx: Receiver<Change>) -> Result<()> {
        let mut next = None;
        while let Some(mut change) = next.take().or_else(|| rx.recv().ok()) {
            if let Change::Camera(id, _) = change {
                let until = Instant::now() + Duration::from_millis(80);
                while let Some(remaining) = until.checked_duration_since(Instant::now()) {
                    let Ok(event) = rx.recv_timeout(remaining) else {
                        break;
                    };
                    if matches!(event,Change::Camera(key,_) if key==id) {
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

#[cfg(test)]
mod tests {
    use super::*;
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
        store.writer(rx)?;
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
