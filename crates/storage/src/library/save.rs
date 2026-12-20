use super::{sql_id, thread_columns};
use crate::Store;
use hoop_core::{
    Frame, FrameId, ProjectId,
    library::{Change, LOCAL_USER, Revision},
    tabs::Session,
    workspace::{Files, valid_points},
};
use rusqlite::{Error, Result, params};
use std::{
    sync::mpsc::Receiver,
    time::{Duration, Instant},
};

impl Store {
    fn save_tabs(&self, session: Session) -> Result<()> {
        let tx = self.connection.unchecked_transaction()?;
        tx.execute("DELETE FROM open_tabs", [])?;
        {
            let mut insert = tx.prepare(
                "INSERT INTO open_tabs(position,id,project,x,y,zoom) VALUES(?,?,?,?,?,?)",
            )?;
            for (position, tab) in session.slots.iter().enumerate() {
                insert.execute(params![
                    sql_id(position as u64)?,
                    sql_id(tab.id.0)?,
                    tab.project.map(|p| sql_id(p.0)).transpose()?,
                    tab.camera.origin().x,
                    tab.camera.origin().y,
                    tab.camera.scale()
                ])?;
            }
        }
        tx.execute(
            "INSERT OR REPLACE INTO tab_session(singleton,active,last_id) VALUES(1,?,?)",
            params![sql_id(session.active.0)?, sql_id(session.last.0)?],
        )?;
        tx.commit()
    }

    fn save_batch(
        &self,
        project: ProjectId,
        files: Option<Files>,
        revisions: Vec<Revision>,
    ) -> Result<()> {
        if !Revision::valid_batch(project, &revisions) {
            return Err(Error::InvalidQuery);
        }
        let tx = self.connection.unchecked_transaction()?;
        let root = files
            .map(|mut files| {
                files.retain(|path, _| !path.starts_with("legacy/"));
                self.blobs.save_files(&files)
            })
            .transpose()?;
        let batch = revisions.first().map(|rev| rev.log.commit);
        // Advance the counter once per batch in the same transaction as the
        // manifest and revisions. File-only saves leave it untouched.
        if tx.execute(
            "UPDATE projects SET files=COALESCE(?1,files), last_commit=COALESCE(?2,last_commit)
             WHERE id=?3 AND (?2 IS NULL OR ?2=last_commit+1)",
            params![
                root,
                batch.map(|id| sql_id(id.0)).transpose()?,
                sql_id(project.0)?
            ],
        )? != 1
        {
            return Err(Error::QueryReturnedNoRows);
        }
        for rev in revisions {
            write_revision(&tx, rev, &self.blobs)?;
        }
        self.blobs.commit(tx)
    }

    fn save_layout(&self, id: FrameId, points: &[u32], updates: &[Frame]) -> Result<()> {
        let tx = self.connection.unchecked_transaction()?;
        let project = sql_id(id.project.0)?;
        let number = sql_id(id.number)?;
        let (old_width, height): (f64, f64) = tx.query_row(
            "SELECT width,height FROM frames WHERE project=? AND number=?",
            params![project, number],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        if !valid_points(points, height) {
            return Err(Error::InvalidQuery);
        }

        // A reflow is one change. Never apply just the surviving neighbors,
        // or use another project's frame number against this project.
        let mut width = None;
        {
            let mut update =
                tx.prepare("UPDATE frames SET x=?,width=? WHERE project=? AND number=?")?;
            for frame in updates {
                let (origin, w, _) = frame.bounds.geometry();
                if frame.id.project != id.project {
                    return Err(Error::InvalidQuery);
                }
                if frame.id == id {
                    if width.is_some() {
                        return Err(Error::InvalidQuery);
                    }
                    width = Some(w);
                }
                if update.execute(params![origin.x, w, project, sql_id(frame.id.number)?])? != 1 {
                    return Err(Error::QueryReturnedNoRows);
                }
            }
        }
        let width = width.ok_or(Error::InvalidQuery)?;
        if width != old_width {
            scale_comments(&tx, id, width / old_width, 1.)?;
        }
        tx.execute(
            "INSERT INTO frame_metadata(project,frame,points) VALUES(?,?,?)
                ON CONFLICT(project,frame) DO UPDATE SET points=excluded.points",
            params![project, number, serde_json::json!(points).to_string()],
        )?;
        tx.commit()
    }

    fn delete_frame(&self, id: FrameId) -> Result<()> {
        let tx = self.connection.unchecked_transaction()?;
        let project = sql_id(id.project.0)?;
        let number = sql_id(id.number)?;

        // Archived originals are read-only project files and outlive their frames.
        for table in ["comments", "revisions", "frame_metadata"] {
            tx.execute(
                &format!("DELETE FROM {table} WHERE project=? AND frame=?"),
                params![project, number],
            )?;
        }
        if tx.execute(
            "DELETE FROM frames WHERE project=? AND number=?",
            params![project, number],
        )? != 1
        {
            return Err(Error::QueryReturnedNoRows);
        }
        tx.execute(
            "UPDATE projects SET next_frame=max(next_frame,?+1) WHERE id=?",
            params![number, project],
        )?;
        tx.commit()
    }

    pub fn save(&self, change: Change) -> Result<()> {
        let db = &self.connection;
        let count = match change {
            Change::Tabs(session) => return self.save_tabs(session),
            Change::Comment(c) => {
                let tx = db.unchecked_transaction()?;
                let id = sql_id(c.id.0)?;
                tx.execute(
                    "INSERT INTO comments(id,project,frame,x,y,body,author_id,iteration) VALUES(?,?,?,?,?,?,?,?)",
                    params![id,sql_id(c.frame.project.0)?,sql_id(c.frame.number)?,c.point.x,c.point.y,c.text,c.author.map(|u|sql_id(u.0)).transpose()?,sql_id(c.iteration.0)?],
                )?;
                tx.execute(
                    "INSERT INTO comment_info(id,width,height,created,solved) VALUES(?,?,?,?,?)",
                    params![id,c.area.map(|a|a.0),c.area.map(|a|a.1),c.created,c.solved],
                )?;
                return tx.commit();
            }
            Change::DeleteComment(id) => db.execute("DELETE FROM comments WHERE id=?", [sql_id(id.0)?])?,
            Change::Solve(id, solved) => db.execute(
                "INSERT INTO comment_info(id,solved) VALUES(?1,?2) ON CONFLICT(id) DO UPDATE SET solved=?2",
                params![sql_id(id.0)?,solved],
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
            Change::Layout(id, points, updates) => return self.save_layout(id, &points, &updates),
            Change::DeleteFrame(id) => return self.delete_frame(id),
            Change::Workspace(project, files, revisions) => {
                return self.save_batch(project, Some(files), revisions);
            }
            Change::Commit(revisions) => {
                let Some(first) = revisions.first() else {
                    return Ok(());
                };
                return self.save_batch(first.frame.id.project, None, revisions);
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
                db.execute("UPDATE preferences SET appearance=?", [a.key()])?
            }
            Change::Link(id, thread) => {
                let (provider, key) = thread_columns(thread.as_ref());
                db.execute(
                    "UPDATE projects SET provider=?, thread_id=? WHERE id=?",
                    params![provider, key, sql_id(id.0)?],
                )?
            }
            Change::Create(id, d) => {
                let (provider, key) = thread_columns(d.thread.as_ref());
                db.execute(
                    "INSERT INTO projects(id,name,provider,thread_id,created) VALUES(?,?,?,?,?)",
                    params![sql_id(id.0)?, d.name, provider, key, d.created],
                )?
            }
            Change::Camera(id, c) => {
                // Writer coalescing never crosses a session change. Save both
                // the active view and the seed used by future tabs atomically.
                let tx = db.unchecked_transaction()?;
                let values = params![c.origin().x, c.origin().y, c.scale(), sql_id(id.0)?];
                if tx.execute("UPDATE projects SET x=?,y=?,zoom=? WHERE id=?", values)? != 1 {
                    return Err(Error::QueryReturnedNoRows);
                }
                tx.execute("UPDATE open_tabs SET x=?,y=?,zoom=? WHERE project=?
                    AND id=(SELECT active FROM tab_session WHERE singleton=1)", values)?;
                return tx.commit();
            }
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

fn write_revision(
    tx: &rusqlite::Transaction<'_>,
    rev: Revision,
    blobs: &crate::blobs::Blobs,
) -> Result<()> {
    let project = sql_id(rev.frame.id.project.0)?;
    let number = sql_id(rev.frame.id.number)?;
    let iteration = sql_id(rev.meta.iteration.0)?;
    let previous: i64 = tx.query_row(
        "SELECT COALESCE((SELECT iteration FROM frame_metadata WHERE project=? AND frame=?), 0)",
        params![project, number],
        |row| row.get(0),
    )?;
    if previous.checked_add(1) != Some(iteration) {
        return Err(Error::InvalidQuery);
    }
    let snapshot = blobs.save_snapshot(rev.log.snapshot.as_deref().ok_or(Error::InvalidQuery)?)?;
    let (point, width, height) = rev.frame.bounds.geometry();
    tx.execute(
        "INSERT INTO frames(project,number,x,y,width,height,name) VALUES(?1,?2,?3,?4,?5,?6,?7)
         ON CONFLICT(project,number) DO UPDATE SET x=?3,y=?4,width=?5,height=?6,name=?7",
        params![project, number, point.x, point.y, width, height, rev.name],
    )?;
    let m = rev.meta;
    tx.execute(
        "INSERT INTO frame_metadata(project,frame,favorite,created,updated,iteration,snapshot)
         VALUES(?1,?2,?3,?4,?5,?6,?7) ON CONFLICT(project,frame)
         DO UPDATE SET favorite=?3,created=?4,updated=?5,iteration=?6,snapshot=?7,points=NULL",
        params![
            project, number, m.favorite, m.created, m.updated, iteration, snapshot
        ],
    )?;
    tx.execute(
        "INSERT INTO revisions(project,batch,frame,created,iteration,message,snapshot) VALUES(?,?,?,?,?,?,?)",
        params![
            project,
            sql_id(rev.log.commit.0)?,
            number,
            rev.log.created,
            iteration,
            rev.log.message,snapshot
        ],
    )?;
    if let Some((sx, sy)) = rev.anchor_scale {
        scale_comments(tx, rev.frame.id, sx, sy)?;
    }
    Ok(())
}

fn scale_comments(tx: &rusqlite::Transaction<'_>, id: FrameId, sx: f64, sy: f64) -> Result<()> {
    if !sx.is_finite() || !sy.is_finite() || sx <= 0. || sy <= 0. {
        return Err(Error::InvalidQuery);
    }
    let project = sql_id(id.project.0)?;
    let number = sql_id(id.number)?;
    tx.execute(
        "UPDATE comments SET x=x*?,y=y*? WHERE project=? AND frame=?",
        params![sx, sy, project, number],
    )?;
    tx.execute(
        "UPDATE comment_info SET width=width*?,height=height*?
         WHERE id IN (SELECT id FROM comments WHERE project=? AND frame=?)",
        params![sx, sy, project, number],
    )?;
    Ok(())
}
