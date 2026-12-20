use super::{Canvas, day_label, locale, read_camera, read_id, read_thread, sql_id};
use crate::{Store, blobs::Reader};
use chrono::{Datelike, Local, TimeZone};
use hoop_core::library::{
    Appearance, Comment, Details, Entry, Library, Log, Metadata, User, UserId,
};
use hoop_core::tabs::{Session, Tab, Tabs};
use hoop_core::workspace::Files;
use hoop_core::{
    Bounds, Camera, CanvasPoint, Command, CommentId, CommitId, FrameId, FramePoint, Iteration,
    Project, ProjectId, TabId,
};
use rusqlite::{Error, OptionalExtension, Result, params};
use std::collections::BTreeMap;

impl Store {
    pub(super) fn index(&self) -> Result<Library> {
        let db = &self.connection;
        let last_comment = db.query_row("SELECT last_id FROM comment_counter", [], |row| {
            read_id(row, 0).map(CommentId)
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
        let appearance = db.query_row("SELECT appearance FROM preferences", [], |r| {
            Ok(Appearance::from_key(&r.get::<_, String>(0)?).unwrap_or_default())
        })?;
        // The welcome screen needs neither time zone nor locale lookup.
        let mut calendar = None;
        // Project IDs usually follow creation time. Reuse the last localized
        // day label without building a second index of the entire library.
        let mut last_day: Option<(chrono::NaiveDate, String)> = None;
        let mut statement = db.prepare(
            "SELECT id,name,provider,thread_id,created,x,y,zoom,last_commit
             FROM projects ORDER BY id",
        )?;
        let projects = statement
            .query_map([], |r| {
                let (year, locale) =
                    *calendar.get_or_insert_with(|| (Local::now().year(), locale()));
                let created = r.get(4)?;
                let id = ProjectId(read_id(r, 0)?);
                Ok(Entry {
                    files: Files::new(),
                    generation: 0,
                    activity: Default::default(),
                    last_commit: CommitId(read_id(r, 8)?),
                    log: Vec::new(),
                    metadata: BTreeMap::new(),
                    comments: Vec::new(),
                    project: Project::new(id),
                    details: Details {
                        name: r.get(1)?,
                        thread: read_thread(r.get(2)?, r.get(3)?)?,
                        created,
                        date: Local
                            .timestamp_opt(created, 0)
                            .single()
                            .map(|t| {
                                let day = t.date_naive();
                                if let Some((previous, label)) = &last_day
                                    && *previous == day
                                {
                                    return label.clone();
                                }
                                let label = day_label(day, year, locale);
                                last_day = Some((day, label.clone()));
                                label
                            })
                            .unwrap_or_default(),
                    },
                    camera: read_camera(r, 5)?,
                })
            })?
            .collect::<Result<Vec<_>>>()?;
        Ok(Library::restore(
            self.load_tabs()?,
            last_comment,
            users,
            projects,
            appearance,
        ))
    }

    pub(super) fn canvas(
        &self,
        id: ProjectId,
        created: i64,
        reader: &mut Reader<'_>,
    ) -> Result<Canvas> {
        let db = &self.connection;
        let mut project = Project::new(id);
        let mut metadata = BTreeMap::new();
        let mut frames = db.prepare_cached(
            "SELECT f.number,x,y,width,height,name,m.favorite,m.created,m.updated,
                    COALESCE(m.iteration,0),m.snapshot,m.points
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
            project.reserve_numbers(read_id(row, 0)?);
            let frame = project
                .execute(Command::Create {
                    bounds: b,
                    name: row.get::<_, Option<String>>(5)?.as_deref(),
                })
                .map_err(|_| Error::InvalidQuery)?;
            let iteration = Iteration(read_id(row, 9)?);
            let mut current = if let Some(key) = row.get::<_, Option<String>>(10)? {
                reader.snapshot(&key, iteration)?.meta.clone()
            } else {
                Metadata::default()
            };
            if let Some(points) = row.get::<_, Option<String>>(11)? {
                current.breakpoints =
                    serde_json::from_str(&points).map_err(|_| Error::InvalidQuery)?;
            }
            metadata.insert(
                frame,
                Metadata {
                    favorite: row.get::<_, Option<bool>>(6)?.unwrap_or_default(),
                    created: row.get::<_, Option<i64>>(7)?.unwrap_or(created),
                    updated: row.get::<_, Option<i64>>(8)?.unwrap_or(created),
                    iteration,
                    ..current
                },
            );
            if frame.number != read_id(row, 0)? {
                return Err(Error::InvalidQuery);
            }
        }
        let (next, root) = db.query_row(
            "SELECT next_frame,files FROM projects WHERE id=?",
            [sql_id(id.0)?],
            |r| Ok((read_id(r, 0)?, r.get::<_, Option<String>>(1)?)),
        )?;
        project.reserve_numbers(next);
        let mut files = root
            .map(|key| reader.files(&key))
            .transpose()?
            .unwrap_or_default();
        let mut legacy = db.prepare_cached(
            "SELECT a.frame,a.blob,m.snapshot IS NULL
             FROM archived_sources a LEFT JOIN frame_metadata m USING(project,frame)
             WHERE a.project=?",
        )?;
        let mut rows = legacy.query([sql_id(id.0)?])?;
        while let Some(row) = rows.next()? {
            let frame = FrameId {
                project: id,
                number: read_id(row, 0)?,
            };
            let source = reader.source(&row.get::<_, String>(1)?)?;
            files.insert(format!("legacy/{}.txt", frame.number), source);
            if row.get::<_, bool>(2)?
                && let Some(m) = metadata.get_mut(&frame)
            {
                m.content = "export default function Legacy(){return <p className='p-6'>Legacy design · original source archived</p>}".into();
            }
        }
        let mut revisions = db.prepare_cached(
            "SELECT batch,frame,created,iteration,message,snapshot FROM revisions
             WHERE project=? ORDER BY batch,frame",
        )?;
        let log = revisions
            .query_map([sql_id(id.0)?], |row| {
                let iteration = Iteration(read_id(row, 3)?);
                Ok(Log {
                    snapshot: row
                        .get::<_, Option<String>>(5)?
                        .map(|key| reader.snapshot(&key, iteration))
                        .transpose()?,
                    commit: CommitId(read_id(row, 0)?),
                    frame: FrameId {
                        project: id,
                        number: read_id(row, 1)?,
                    },
                    created: row.get(2)?,
                    iteration,
                    message: row.get(4)?,
                })
            })?
            .collect::<Result<Vec<_>>>()?;
        let mut notes = db.prepare_cached(
            "SELECT frame,x,y,body,author_id,c.id,width,height,COALESCE(i.created,?1),COALESCE(solved,0),c.iteration
             FROM comments c LEFT JOIN comment_info i USING(id)
             WHERE project=?2 ORDER BY 9,c.id",
        )?;
        let comments = notes
            .query_map(params![created, sql_id(id.0)?], |row| {
                Ok(Comment {
                    iteration: Iteration(read_id(row, 10)?),
                    id: CommentId(read_id(row, 5)?),
                    area: row.get::<_, Option<f64>>(6)?.zip(row.get(7)?),
                    created: row.get(8)?,
                    solved: row.get(9)?,
                    frame: FrameId {
                        project: id,
                        number: read_id(row, 0)?,
                    },
                    point: FramePoint {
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
            files,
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
                "SELECT t.id,p.id,t.x,t.y,t.zoom FROM open_tabs t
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
                    id: TabId(read_id(row, 0)?),
                    project,
                    camera: if project.is_some() {
                        read_camera(row, 2)?
                    } else {
                        Camera::default()
                    },
                })
            })?
            .collect::<Result<Vec<_>>>()?;
        Ok(Tabs::restore(Session {
            slots,
            active: TabId(active),
            last: TabId(last),
        }))
    }
}
