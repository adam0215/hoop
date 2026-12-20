//! Shared controls and a native cursor for expandable feedback.
use crate::tooltip::Tooltip;
use crate::{
    chrome::{Chrome, Controls},
    corners,
    icons::Symbol,
};
use hoop_domain::{CommentId, FrameId, Iteration};
use rune::{Cursor, CursorImage, El, el, row};
use std::sync::LazyLock;

pub trait SidebarControls: Controls {
    fn toggle_history(&mut self);
    fn hover_version(&mut self, _frame: FrameId, _iteration: Iteration, _inside: bool) {}
    fn use_version(&mut self, _frame: FrameId, _iteration: Iteration, _duplicate: bool) {}
    fn review_frame(&mut self, frame: FrameId, size: (f32, f32));
    fn expand_comment(&mut self, id: CommentId);
    fn solve_comment(&mut self, id: CommentId, solved: bool);
    fn remove_comment(&mut self, id: CommentId);
}

impl Chrome {
    pub(super) fn version_actions<S: SidebarControls>(
        &self,
        frame: FrameId,
        name: &str,
        iteration: Iteration,
        current: bool,
    ) -> El {
        let button = |action: &str, title: &str, icon: Symbol, duplicate| {
            let title = format!("{title} v{iteration}");
            el().key(format!("version-{action}-{}-{iteration}", frame.number))
                .size(28., 28.)
                .role("button")
                .label(format!("{title} · {name}"))
                .tip::<S>(title, rune::Side::Top)
                .focusable(true)
                .cursor(Cursor::Pointer)
                .center()
                .radius(corners::CONTROL)
                .hover_fill(self.line)
                .child(icon.draw(16., self.fg))
                .on_press(move |s: &mut S| s.use_version(frame, iteration, duplicate))
        };
        let mut actions = row();
        if !current {
            actions = actions.child(button("revert", "Revert to", Symbol::Revert, false));
        }
        actions.child(button("duplicate", "Duplicate", Symbol::Duplicate, true))
    }

    pub(crate) fn review_actions<S: SidebarControls>(
        &self,
        id: CommentId,
        solved: bool,
        overlay: bool,
    ) -> El {
        let scope = if overlay { "overlay" } else { "comment" };
        let button = |action: &str, title: &'static str, icon: Symbol| {
            el().key(format!("{scope}-{action}-{id}"))
                .size(26., 26.)
                .role("button")
                .label(title)
                .focusable(true)
                .cursor(Cursor::Pointer)
                .center()
                .radius(corners::CONTROL)
                .hover_fill(self.hover)
                .child(icon.draw(16., self.fg))
        };
        let title = crate::tooltip::solve_label(solved);
        row()
            .size(52., 26.)
            .child(
                button("solve", title, Symbol::Selected)
                    .live_tip::<S>(crate::tooltip::Subject::Solve(id), rune::Side::Top)
                    .on_press(move |s: &mut S| s.solve_comment(id, !solved)),
            )
            .child(
                button("delete", "Delete comment", Symbol::Delete)
                    .tip::<S>("Delete comment", rune::Side::Top)
                    .on_press(move |s: &mut S| s.remove_comment(id)),
            )
    }
}

pub(super) fn expand_cursor(expanded: bool) -> Cursor {
    static CURSORS: LazyLock<[Cursor; 2]> = LazyLock::new(|| [build(false), build(true)]);
    CURSORS[usize::from(expanded)]
}

// Two mirrored chevrons on a contrast disc. Keep the hotspot between them
// so expanding under the pointer does not displace the next click.
fn build(expanded: bool) -> Cursor {
    const SIDE: u32 = 48;
    let mut rgba = Vec::with_capacity((SIDE * SIDE * 4) as usize);
    for row in 0..SIDE {
        for col in 0..SIDE {
            let x = (col as f32 - 23.5).abs();
            let y = (row as f32 - 23.5).abs();
            let edge = (22.5 - x.hypot(y)).clamp(0., 1.);
            let tip = if expanded { 4. + x } else { 12. - x };
            let ink =
                ((3. - (y - tip).abs()).clamp(0., 1.) * (9.5 - x).clamp(0., 1.) * 235.) as u8 + 20;
            rgba.extend_from_slice(&[ink, ink, ink, (edge * 244.) as u8]);
        }
    }
    CursorImage::rgba(SIDE, SIDE, &rgba, [24, 24], 2.)
        .map(Cursor::Image)
        .unwrap_or(Cursor::Pointer)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cursor_flips_and_is_cached() {
        assert!(matches!(expand_cursor(true), Cursor::Image(_)));
        assert_ne!(expand_cursor(true), expand_cursor(false));
        assert_eq!(expand_cursor(true), expand_cursor(true));
    }
}
