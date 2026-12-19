//! Shared controls and a native cursor for expandable feedback.
use crate::{
    chrome::{Chrome, Controls},
    corners,
    icons::Symbol,
    typography,
};
use hoop_domain::FrameId;
use rune::{Cursor, CursorImage, El, HelpLook, el, row};
use std::sync::LazyLock;

pub trait SidebarControls: Controls {
    fn toggle_history(&mut self);
    fn review_frame(&mut self, frame: FrameId, size: (f32, f32));
    fn expand_comment(&mut self, id: u64);
    fn solve_comment(&mut self, id: u64, solved: bool);
    fn remove_comment(&mut self, id: u64);
}

impl Chrome {
    pub fn tooltips<S: 'static>(&self, cx: &mut rune::Cx<S>) {
        // Rune keeps an open tooltip warm on transitions between adjacent buttons.
        cx.help_look(
            HelpLook::system(self.dark)
                .fill(self.fg)
                .ink(self.bg)
                .ring(1., self.line)
                .font(typography::CAPTION)
                .padding(9., 5.)
                .radius(corners::CONTROL)
                .delay(0.38)
                .skip_delay(0.35)
                .fade(0.07, 0.05, 0.98)
                .arrow(5.),
        );
    }

    pub(crate) fn review_actions<S: SidebarControls>(
        &self,
        id: u64,
        solved: bool,
        overlay: bool,
    ) -> El {
        let scope = if overlay { "overlay" } else { "comment" };
        let button = |action: &str, title: &'static str, icon: Symbol| {
            el().key(format!("{scope}-{action}-{id}"))
                .size(26., 26.)
                .role("button")
                .label(title)
                .help(title)
                .help_above()
                .focusable(true)
                .cursor(Cursor::Pointer)
                .center()
                .radius(corners::CONTROL)
                .hover_fill(self.hover)
                .child(icon.draw(16., self.fg))
        };
        let title = if solved {
            "Reopen comment"
        } else {
            "Mark as solved"
        };
        row()
            .size(52., 26.)
            .child(
                button("solve", title, Symbol::Selected)
                    .on_press(move |s: &mut S| s.solve_comment(id, !solved)),
            )
            .child(
                button("delete", "Delete comment", Symbol::Delete)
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
