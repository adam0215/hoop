use crate::Store;
use chrono::{Datelike, Local, Locale, TimeZone};
use hoop_core::library::LOCAL_USER;
use hoop_core::{
    Camera, CanvasPoint, FrameId, Project,
    library::{Comment, Details, Library, Log, Metadata, Provider, ThreadRef},
    workspace::Files,
};
use rusqlite::{Error, Result};
use std::collections::BTreeMap;

mod load;
mod save;
mod schema;
#[cfg(test)]
mod tests;

fn read_id(row: &rusqlite::Row<'_>, column: usize) -> Result<u64> {
    let value = row.get::<_, i64>(column)?;
    u64::try_from(value).map_err(|_| Error::IntegralValueOutOfRange(column, value))
}

fn read_camera(row: &rusqlite::Row<'_>, column: usize) -> Result<Camera> {
    let origin = CanvasPoint {
        x: row.get(column)?,
        y: row.get(column + 1)?,
    };
    Ok(Camera::new(origin, row.get(column + 2)?).unwrap_or_default())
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

fn thread_columns(thread: Option<&ThreadRef>) -> (Option<&str>, Option<&str>) {
    thread.map(|t| (t.provider().key(), t.id())).unzip()
}

fn read_thread(provider: Option<String>, id: Option<String>) -> Result<Option<ThreadRef>> {
    match (provider, id) {
        (None, None) => Ok(None),
        (Some(key), Some(id)) => Provider::from_key(&key)
            .and_then(|provider| ThreadRef::new(provider, &id))
            .map(Some)
            .ok_or(Error::InvalidQuery),
        _ => Err(Error::InvalidQuery),
    }
}

pub fn local_project(name: String) -> Details {
    let created = Local::now().timestamp();
    Details {
        name,
        created,
        date: date(created),
        thread: None,
    }
}

/// The second half of a single SQLite snapshot. Only canvas data is
/// installed, so registration, settings and projects added meanwhile survive.
pub struct Canvases(Vec<Canvas>);

struct Canvas {
    files: Files,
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
            entry.files = canvas.files;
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
        self.load_with_previews(publish, |_, _, _| {})
    }

    /// Hand off the current tab's frames before loading other projects.
    /// The callback only queues work, never renders inside the transaction.
    pub fn load_with_previews(
        &self,
        publish: impl FnOnce(Library),
        preview: impl FnOnce(&Project, &BTreeMap<FrameId, Metadata>, Camera),
    ) -> Result<Canvases> {
        self.migrate()?;
        let tx = self.connection.unchecked_transaction()?;
        let library = self.index()?;
        let active = library.tabs.active();
        let mut projects: Vec<_> = library
            .projects
            .iter()
            .map(|e| (e.project.id(), e.details.created))
            .collect();
        let first = active
            .project
            .filter(|_| library.users.contains_key(&LOCAL_USER))
            .and_then(|id| projects.binary_search_by_key(&id, |p| p.0).ok());
        publish(library);
        let mut reader = self.blobs.reader()?;
        let mut canvases = Vec::with_capacity(projects.len());
        if let Some(i) = first {
            let (id, created) = projects.remove(i);
            let canvas = self.canvas(id, created, &mut reader)?;
            preview(&canvas.project, &canvas.metadata, active.camera);
            canvases.push(canvas);
        }
        for (id, created) in projects {
            canvases.push(self.canvas(id, created, &mut reader)?);
        }
        // Installation zips the canvases with the original project index.
        if let Some(i) = first {
            canvases[..=i].rotate_left(1);
        }
        tx.commit()?;
        Ok(Canvases(canvases))
    }
}
