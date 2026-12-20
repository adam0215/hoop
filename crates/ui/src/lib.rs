//! Native review surface. Rebuild on committed camera or project changes.
#![no_std]
extern crate alloc;
use alloc::{
    collections::{BTreeMap, VecDeque},
    format,
};
use hoop_core::{Camera, Command, Error, FrameId, Project};
use hoop_design::{Cx, Preview, Surface, Theme, Tile};

/// FIFO by arrival, bounded by decoded RGBA bytes. No eviction during paint.
#[derive(Default)]
struct Previews {
    entries: BTreeMap<FrameId, Preview>,
    order: VecDeque<FrameId>,
    bytes: u64,
}

impl Previews {
    const MAX_ENTRIES: usize = 512;

    fn insert(&mut self, id: FrameId, preview: Preview, limit: u64) -> bool {
        let size = preview.byte_len();
        if size > limit {
            return false;
        }
        if let Some(old) = self.entries.remove(&id) {
            self.bytes -= old.byte_len();
            self.order.retain(|key| *key != id);
        }
        while self.bytes > limit - size || self.entries.len() >= Self::MAX_ENTRIES {
            let Some(key) = self.order.pop_front() else {
                return false;
            };
            if let Some(old) = self.entries.remove(&key) {
                self.bytes -= old.byte_len();
            }
        }
        self.entries.insert(id, preview);
        self.order.push_back(id);
        self.bytes += size;
        true
    }

    fn get(&self, id: FrameId) -> Option<&Preview> {
        self.entries.get(&id)
    }
}

pub struct Review {
    project: Project,
    camera: Camera,
    theme: Theme,
    previews: Previews,
    last_error: Option<Error>,
}

impl Review {
    pub fn new(project: Project, camera: Camera, dark: bool) -> Self {
        Self {
            project,
            camera,
            theme: Theme::new(dark),
            previews: Previews::default(),
            last_error: None,
        }
    }

    pub fn project(&self) -> &Project {
        &self.project
    }
    pub fn project_mut(&mut self) -> &mut Project {
        &mut self.project
    }
    pub fn set_camera(&mut self, camera: Camera) {
        self.camera = camera;
    }
    pub fn last_error(&self) -> Option<Error> {
        self.last_error
    }

    #[must_use]
    pub fn cache_preview(&mut self, id: FrameId, preview: Preview) -> bool {
        self.project.frame(id).is_some() && self.previews.insert(id, preview, 64 * 1024 * 1024)
    }

    pub fn view(&self, cx: &mut Cx<Self>) -> Surface<'_> {
        let mut surface = self.theme.surface().on_background_press(|s: &mut Self| {
            s.project.clear_selection();
        });
        let (width, height) = cx.window_size();
        let Ok(viewport) = self.camera.viewport(width.into(), height.into()) else {
            return surface;
        };
        for (id, rect) in self.project.scene().visible(viewport) {
            let tile = Tile {
                key: format!("frame-{}-{}", id.project.0, id.number),
                label: self.project.frame_name(id).unwrap_or_default().into(),
                rect,
                selected: self.project.selected() == Some(id),
                preview: self.previews.get(id),
            };
            surface = surface.tile(tile, move |s: &mut Self| {
                s.last_error = s.project.execute(Command::Select(id)).err();
            });
        }
        surface
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;
    use hoop_core::ProjectId;

    #[test]
    fn preview_replacement_and_eviction_respect_budget() -> Result<(), &'static str> {
        let id = |number| FrameId {
            project: ProjectId(1),
            number,
        };
        let image =
            |width| Preview::from_rgba(width, 1, vec![0; width as usize * 4]).ok_or("preview");
        let mut cache = Previews::default();
        assert!(cache.insert(id(1), image(1)?, 8));
        assert!(cache.insert(id(2), image(1)?, 8));
        assert!(!cache.insert(id(1), image(3)?, 8));
        assert!(cache.get(id(1)).is_some());
        assert!(cache.insert(id(1), image(2)?, 8));
        assert!(cache.get(id(2)).is_none());
        assert_eq!(cache.bytes, 8);
        assert!(Preview::from_rgba(2, 2, vec![0; 4]).is_none());
        Ok(())
    }
}

pub mod desktop;
