use super::{Chrome, Panel, ReviewKind, ReviewRow, SidebarControls, panel_inset};
use crate::chrome::{Action, Controls, TextEdit};
use hoop_domain::{FrameId, ProjectId, UserId};
use rune::{Env, Runtime};

#[test]
fn narrow_windows_stack_panels_in_one_rail() {
    assert_eq!(panel_inset(1440., false, false), 0.);
    assert_eq!(panel_inset(1440., true, false), 344.);
    assert_eq!(panel_inset(1440., false, true), 344.);
    assert_eq!(panel_inset(1440., true, true), 672.);
    assert_eq!(panel_inset(900., true, true), 344.);
}

struct State {
    expanded: bool,
    solved: bool,
    removed: bool,
    focused: Option<FrameId>,
    edit: TextEdit,
}

impl Controls for State {
    fn act(&mut self, _: Action) {}
    fn name(&mut self) -> &mut TextEdit {
        &mut self.edit
    }
    fn search(&mut self) -> &mut TextEdit {
        &mut self.edit
    }
}

impl SidebarControls for State {
    fn toggle_history(&mut self) {}
    fn review_frame(&mut self, id: FrameId, _: (f32, f32)) {
        self.focused = Some(id);
    }
    fn expand_comment(&mut self, id: u64) {
        assert_eq!(id, 12);
        self.expanded = !self.expanded;
    }
    fn solve_comment(&mut self, id: u64, solved: bool) {
        assert_eq!(id, 12);
        self.solved = solved;
    }
    fn remove_comment(&mut self, id: u64) {
        assert_eq!(id, 12);
        self.removed = true;
    }
}

#[test]
fn bubble_disclosure_and_header_actions_are_independent() -> Result<(), &'static str> {
    const FRAME: FrameId = FrameId {
        project: ProjectId(1),
        number: 3,
    };
    let mut rt = Runtime::new(
        State {
            expanded: false,
            solved: false,
            removed: false,
            focused: None,
            edit: TextEdit::new(""),
        },
        |state, cx| {
            let chrome = Chrome::new(true);
            chrome.tooltips(cx);
            let mut rows = vec![];
            if !state.removed {
                rows.push(ReviewRow {
                    frame: FRAME,
                    frame_name: "Cover",
                    body: "One\nTwo\nThree\nFour\nFive",
                    day: "12 Jun".into(),
                    time: "15:27".into(),
                    kind: ReviewKind::Comment {
                        id: 12,
                        solved: state.solved,
                        expanded: state.expanded,
                        author: Some((UserId(1), "Lou Reed", "LR")),
                    },
                });
            }
            chrome.panel::<State>(Panel::Comments, rows, (316., 520.), 520.)
        },
        (316., 520.),
        Env::new(true, 1.),
    );
    rt.frame(0.);
    let (x, y) = rt.find("comment-12").ok_or("missing bubble")?;
    rt.pointer_move(x, y);
    rt.frame(0.016);
    assert_eq!(rt.cursor(), super::review::expand_cursor(false));
    rt.click("comment-12");
    assert!(rt.state.expanded);
    rt.settle_all();
    rt.frame(0.016);
    assert_eq!(rt.cursor(), super::review::expand_cursor(true));
    let (_, new_y) = rt.find("comment-12").ok_or("missing expanded bubble")?;
    assert!(
        (new_y - y - 20.).abs() < 1.,
        "one extra line on each side of the midpoint: {y} to {new_y}"
    );
    rt.click("comment-12");
    assert!(!rt.state.expanded);
    rt.click("comment-frame-12");
    assert_eq!(rt.state.focused, Some(FRAME));
    let (x, y) = rt.find("comment-solve-12").ok_or("solve")?;
    rt.pointer_move(x, y);
    rt.frame(0.016);
    rt.frame(0.2);
    assert!(rt.help_tooltip().is_none());
    rt.frame(0.25);
    assert_eq!(rt.help_tooltip().map(|t| t.0), Some("Mark as solved"));
    let (x, y) = rt.find("comment-delete-12").ok_or("delete")?;
    rt.pointer_move(x, y);
    rt.frame(0.016);
    assert_eq!(rt.help_tooltip().map(|t| t.0), Some("Delete comment"));
    rt.click("comment-solve-12");
    assert!(rt.state.solved);
    rt.click("comment-solve-12");
    assert!(!rt.state.solved);
    rt.click("comment-delete-12");
    assert!(rt.find("comment-12").is_none());
    Ok(())
}
