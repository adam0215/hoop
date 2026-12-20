use super::{Change, Comment, LOCAL_USER, Library};
use crate::{CanvasPoint, Command, CommentId, FrameId, FramePoint, Iteration};

impl Library {
    pub fn move_frame(&mut self, id: FrameId, origin: CanvasPoint) -> Option<Change> {
        self.entry_mut(id.project)?
            .project
            .execute(Command::Move(id, origin))
            .ok()?;
        self.entry_mut(id.project)?.generation += 1;
        Some(Change::Move(id, origin))
    }

    pub fn favorite(&mut self, id: FrameId, favorite: bool) -> Option<Change> {
        let entry = self.entry_mut(id.project)?;
        entry.project.frame(id)?;
        entry.metadata.entry(id).or_default().favorite = favorite;
        entry.generation += 1;
        Some(Change::Favorite(id, favorite))
    }

    /// ```compile_fail
    /// use hoop_core::{CanvasPoint, FrameId, library::Library};
    /// fn wrong(lib: &mut Library, frame: FrameId, point: CanvasPoint) {
    ///     lib.comment(frame, point, None, "Note", 1);
    /// }
    /// ```
    pub fn comment(
        &mut self,
        id: FrameId,
        point: FramePoint,
        area: Option<(f64, f64)>,
        text: &str,
        created: i64,
    ) -> Option<Change> {
        let iteration = self.entry(id.project)?.meta(id)?.iteration;
        self.comment_at(id, iteration, point, area, text, created)
    }

    pub fn comment_at(
        &mut self,
        id: FrameId,
        iteration: Iteration,
        point: FramePoint,
        area: Option<(f64, f64)>,
        text: &str,
        created: i64,
    ) -> Option<Change> {
        let entry = self.entry(id.project)?;
        if entry.meta(id)?.iteration != iteration
            && !entry
                .log
                .iter()
                .any(|row| row.frame == id && row.iteration == iteration)
        {
            return None;
        }
        self.users.get(&LOCAL_USER)?;
        let text = text.trim();
        let number = self.last_comment.checked_next()?;
        let entry = self.entry_mut(id.project)?;
        let (_, width, height) = entry.project.frame(id)?.bounds.geometry();
        if text.is_empty()
            || !(point.x >= 0. && point.y >= 0. && point.x <= width && point.y <= height)
        {
            return None;
        }
        if let Some((w, h)) = area
            && !(w > 0. && h > 0. && point.x + w <= width && point.y + h <= height)
        {
            return None;
        }
        let comment = Comment {
            iteration,
            id: number,
            author: Some(LOCAL_USER),
            frame: id,
            point,
            area,
            text: text.into(),
            created,
            solved: false,
        };
        let index = entry
            .comments
            .partition_point(|other| other.created <= created);
        entry.comments.insert(index, comment.clone());
        self.last_comment = number;
        Some(Change::Comment(comment))
    }

    pub fn solve(&mut self, id: CommentId, solved: bool) -> Option<Change> {
        let comment = self
            .projects
            .iter_mut()
            .flat_map(|e| &mut e.comments)
            .find(|c| c.id == id)?;
        comment.solved = solved;
        Some(Change::Solve(id, solved))
    }

    /// ```compile_fail
    /// use hoop_core::{TabId, library::Library};
    /// Library::default().delete_comment(TabId(1));
    /// ```
    pub fn delete_comment(&mut self, id: CommentId) -> Option<Change> {
        for entry in &mut self.projects {
            if let Some(index) = entry.comments.iter().position(|c| c.id == id) {
                entry.comments.remove(index);
                return Some(Change::DeleteComment(id));
            }
        }
        None
    }
}
