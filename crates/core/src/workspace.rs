//! Project files are immutable shared blobs. Changing the directory only
//! replaces references. Historical frames retain exactly their imported files.
use crate::{
    Bounds, FrameId, Iteration, ProjectId,
    library::{Change, Edit, Entry, Library, Log, Metadata},
};
use alloc::{collections::BTreeMap, format, string::String, sync::Arc, vec, vec::Vec};

pub type Files = BTreeMap<String, Arc<str>>;
pub const MAX_DIMENSION: u32 = 8192;
pub const MAX_FRAME_PIXELS: u32 = 16_777_216;
pub const MAX_BREAKPOINTS: usize = 3;
pub const MAX_PROJECT_FILES: usize = 1024;
const MIB: usize = 1 << 20;
pub const MAX_PROJECT_BYTES: usize = 16 * MIB;
pub const MAX_ASSET_BYTES: usize = MIB;
pub const MAX_ASSETS_BYTES: usize = 8 * MIB;

#[derive(Default)]
struct Usage {
    files: usize,
    bytes: usize,
    assets: usize,
}

impl Usage {
    fn shared(files: &Files) -> Self {
        let mut usage = Self::default();
        for (path, source) in files {
            if path.starts_with("legacy/") {
                continue;
            }
            usage.files += 1;
            usage.bytes += source.len();
            if path.starts_with("assets/") {
                usage.assets += source.len();
            }
        }
        usage
    }
}

// Count live source once. Archived files and historical dependency snapshots
// are immutable. Never truncate them or block cleanup of an oversized project.
pub fn check_limits(
    e: &Entry,
    files: &Files,
    frames: impl Iterator<Item = (FrameId, usize)>,
) -> Result<(), String> {
    let old = Usage::shared(&e.files);
    let new = Usage::shared(files);
    if new.files > MAX_PROJECT_FILES && new.files > old.files {
        return Err(format!(
            "Project has {} shared files. Limit is {MAX_PROJECT_FILES}. Remove unused files.",
            new.files
        ));
    }
    if new.assets > MAX_ASSETS_BYTES && new.assets > old.assets {
        return Err(format!(
            "Asset data URLs total {} bytes. Limit is 8 MiB. Remove or compress assets.",
            new.assets
        ));
    }
    let current: usize = e.metadata.values().map(|m| m.content.len()).sum();
    let mut total = new.bytes + current;
    for (id, len) in frames {
        total = total - e.meta(id).map_or(0, |m| m.content.len()) + len;
    }
    if total > MAX_PROJECT_BYTES && total > old.bytes + current {
        return Err(format!(
            "Project source and assets total {total} bytes. Limit is 16 MiB. Remove unused files or reduce frame source."
        ));
    }
    Ok(())
}

pub const EMPTY: &str = "export default function Empty() { return null }";
pub fn path(id: FrameId) -> String {
    format!("frames/{}.tsx", id.number)
}
#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    pub meta: Metadata,
    pub name: String,
    pub bounds: Bounds,
}
#[derive(Default, Debug)]
pub struct Activity {
    pub working: Option<FrameId>,
    expires: i64,
    pub latest: Option<FrameId>,
    pub follow: bool,
    pub focus: Option<FrameId>,
    hidden: bool,
    pub playing: Option<FrameId>,
    pub draft_frame: Option<FrameId>,
}
impl Activity {
    pub const TIMEOUT_SECONDS: i64 = 120;

    pub fn working_at(&self, now: i64) -> Option<FrameId> {
        self.working.filter(|_| now < self.expires)
    }
}

impl Entry {
    /// Copy the live sources and just the requested history row for a worker.
    /// No local comments or playback state travel with the snapshot.
    pub fn workspace_snapshot(&self, version: Option<(FrameId, Iteration)>) -> Self {
        Self {
            files: self.files.clone(),
            generation: self.generation,
            last_commit: self.last_commit,
            activity: Default::default(),
            project: self.project.clone(),
            metadata: self.metadata.clone(),
            details: self.details.clone(),
            camera: self.camera,
            comments: Vec::new(),
            log: if let Some((id, iteration)) = version {
                self.revision(id, iteration)
            } else {
                self.log.last()
            }
            .cloned()
            .into_iter()
            .collect(),
        }
    }

    pub fn canvas_ui(&self) -> bool {
        !self.activity.hidden
    }

    /// ```compile_fail
    /// use hoop_core::{CommitId, FrameId, library::Entry};
    /// fn wrong(entry: &Entry, frame: FrameId, commit: CommitId) {
    ///     entry.version(frame, commit);
    /// }
    /// ```
    pub fn version(&self, id: FrameId, iteration: Iteration) -> Option<&Snapshot> {
        self.revision(id, iteration)?.snapshot.as_deref()
    }

    fn revision(&self, id: FrameId, iteration: Iteration) -> Option<&Log> {
        self.log
            .iter()
            .rev()
            .find(|row| row.frame == id && row.iteration == iteration)
    }
    pub fn work(&mut self, frame: Option<FrameId>, now: i64) -> Option<()> {
        if let Some(id) = frame {
            self.project.frame(id)?;
        }
        if self.activity.follow && self.activity.working != frame {
            self.activity.focus = frame
        }
        self.activity.working = frame;
        self.activity.expires = now.saturating_add(Activity::TIMEOUT_SECONDS);
        Some(())
    }
    fn play(&mut self, frame: Option<FrameId>) -> Option<()> {
        if let Some(id) = frame {
            self.project.frame(id)?;
        }
        self.activity.playing = frame;
        Some(())
    }
    pub fn stop_playback(&mut self) {
        self.activity.playing = None;
    }

    pub fn set_draft_frame(&mut self, frame: Option<FrameId>) {
        self.activity.draft_frame = frame.filter(|id| self.project.frame(*id).is_some());
    }

    pub fn take_focus(&mut self) -> Option<FrameId> {
        self.activity.focus.take()
    }

    /// Expire a stale agent marker, or schedule the next check in seconds.
    pub fn tick_work(&mut self, now: i64) -> (bool, Option<u64>) {
        if self.activity.working.is_none() {
            return (false, None);
        }
        if self.activity.working_at(now).is_some() {
            return (false, Some(self.activity.expires.abs_diff(now)));
        }
        self.activity.working = None;
        self.activity.focus = None;
        (true, None)
    }

    pub fn follow(&mut self, on: bool) {
        self.activity.follow = on;
        self.activity.focus = if on { self.activity.working } else { None };
    }
    pub fn latest(&self) -> Option<FrameId> {
        self.activity
            .latest
            .or_else(|| self.log.last().map(|l| l.frame))
    }
}
impl Library {
    pub fn set_playing_frame(
        &mut self,
        project: ProjectId,
        frame: Option<FrameId>,
    ) -> Result<(), &'static str> {
        if self.tabs.active().project != Some(project) || self.tabs.draft {
            return Err("Open the project and finish any draft before playing");
        }
        self.entry_mut(project)
            .ok_or("Unknown project")?
            .play(frame)
            .ok_or("Unknown frame")
    }

    pub fn set_canvas_ui(&mut self, id: ProjectId, enabled: bool) -> Result<(), &'static str> {
        if !enabled && self.tabs.draft {
            return Err("Finish the current comment draft before hiding the canvas UI");
        }
        let entry = self.entry_mut(id).ok_or("Unknown project")?;
        entry.activity.hidden = !enabled;
        Ok(())
    }

    pub fn delete_frame(&mut self, id: FrameId) -> Option<Change> {
        let entry = self.entry_mut(id.project)?;
        if entry.activity.draft_frame == Some(id) {
            return None;
        }
        let index = entry.project.index(id)?;
        entry.project.frames.remove(index);
        entry.project.labels.remove(index);
        if entry.project.selected() == Some(id) {
            entry.project.clear_selection()
        }
        entry.metadata.remove(&id);
        entry.comments.retain(|c| c.frame != id);
        entry.log.retain(|l| l.frame != id);
        for slot in [
            &mut entry.activity.playing,
            &mut entry.activity.latest,
            &mut entry.activity.working,
            &mut entry.activity.focus,
        ] {
            if *slot == Some(id) {
                *slot = None
            }
        }
        entry.generation += 1;
        Some(Change::DeleteFrame(id))
    }

    pub fn use_version(
        &mut self,
        id: FrameId,
        iteration: Iteration,
        duplicate: bool,
        now: i64,
    ) -> Result<Change, String> {
        let entry = self.entry(id.project).ok_or("Unknown project")?;
        let version = entry
            .version(id, iteration)
            .ok_or("No saved source for this version")?;
        let target = if duplicate {
            FrameId {
                number: entry.project.next_number(),
                ..id
            }
        } else {
            id
        };
        check_limits(
            entry,
            &entry.files,
            core::iter::once((target, version.meta.content.len())),
        )?;
        let (mut origin, w, _) = entry
            .project
            .frame(id)
            .ok_or("Unknown frame")?
            .bounds
            .geometry();
        let (_, width, height) = version.bounds.geometry();
        if duplicate {
            // Find the first gap in this row, including when duplicating
            // an older version that is wider than the current frame.
            let mut occupied: Vec<_> = entry
                .project
                .scene()
                .0
                .iter()
                .map(|f| f.bounds.geometry())
                .filter(|(p, _, h)| p.y < origin.y + height && p.y + h > origin.y)
                .map(|(p, w, _)| (p.x, p.x + w))
                .collect();
            occupied.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
            origin.x += w + 40.;
            for (left, right) in occupied {
                if left >= origin.x + width + 40. {
                    break;
                }
                origin.x = origin.x.max(right + 40.);
            }
        }
        let bounds = Bounds::new(origin, width, height).map_err(|_| "Invalid bounds")?;
        let edit = if duplicate {
            Edit::Create {
                name: format!("{} · v{}", version.name, iteration),
                bounds,
                content: String::from(&*version.meta.content),
            }
        } else {
            Edit::Update {
                id,
                name: Some(version.name.clone()),
                bounds: Some(bounds),
                content: Some(String::from(&*version.meta.content)),
            }
        };
        let verb = if duplicate { "Duplicate" } else { "Restore" };
        let mut revisions = self
            .stage(id.project, vec![edit], &format!("{verb} v{iteration}"), now)
            .ok_or("Cannot stage version")?;
        let meta = &mut revisions.first_mut().ok_or("Empty revision")?.meta;
        meta.breakpoints = version.meta.breakpoints.clone();
        meta.dependencies = version.meta.dependencies.clone();
        // Pin only when applying live resources would change the old design.
        meta.pinned = meta.dependencies.iter().any(|(p, s)| {
            if entry.files.get(p) != Some(s) {
                return true;
            }
            // A new sibling can shadow a directory index on extensionless
            // imports even if every saved source is byte-identical.
            if let Some(dir) = p.strip_suffix("/index.tsx")
                && entry.files.contains_key(&format!("{dir}.tsx"))
            {
                return true;
            }
            p.strip_suffix(".tsx")
                .is_some_and(|stem| entry.files.contains_key(stem))
        });
        self.publish(id.project, revisions, None)
            .ok_or_else(|| String::from("Project changed"))
    }

    /// Keep the leading edge fixed. Every origin beyond the trailing edge
    /// moves by the full width delta. Origins in between move proportionally.
    pub fn breakpoint(
        &mut self,
        id: FrameId,
        points: Option<Vec<u32>>,
        width: Option<u32>,
    ) -> Option<Change> {
        let entry = self.entry_mut(id.project)?;
        let (origin, w, h) = entry.project.frame(id)?.bounds.geometry();
        let mut points = points.unwrap_or_else(|| {
            entry
                .meta(id)
                .map(|m| m.breakpoints.clone())
                .unwrap_or_default()
        });
        points.sort_unstable();
        if !valid_points(&points, h) || width.is_some_and(|x| !points.contains(&x)) {
            return None;
        }
        let next = width.map_or(w, f64::from);
        let mut updates = Vec::new();
        for f in entry.project.scene().0 {
            let (mut p, fw, fh) = f.bounds.geometry();
            let bounds = if f.id == id {
                Bounds::new(origin, next, h).ok()?
            } else {
                if next == w || p.x <= origin.x {
                    continue;
                }
                p.x += (next - w) * ((p.x - origin.x) / w).min(1.);
                Bounds::new(p, fw, fh).ok()?
            };
            updates.push(crate::Frame { id: f.id, bounds });
        }
        for f in &updates {
            let index = entry.project.index(f.id)?;
            entry.project.frames[index] = *f;
        }
        for c in entry.comments.iter_mut().filter(|c| c.frame == id) {
            c.point.x *= next / w;
            if let Some((a, _)) = &mut c.area {
                *a *= next / w;
            }
        }
        entry.metadata.entry(id).or_default().breakpoints = points.clone();
        entry.generation += 1;
        Some(Change::Layout(id, points, updates))
    }

    pub fn work(&mut self, project: ProjectId, frame: Option<FrameId>, now: i64) -> Option<()> {
        self.entry_mut(project)?.work(frame, now)
    }
}
pub fn valid_points(points: &[u32], height: f64) -> bool {
    points.len() <= MAX_BREAKPOINTS
        && points.windows(2).all(|p| p[0] < p[1])
        && points.iter().all(|w| {
            (1..=MAX_DIMENSION).contains(w) && f64::from(*w) * height <= f64::from(MAX_FRAME_PIXELS)
        })
}
