use super::{Chrome, Panel, ReviewKind, ReviewRow, SidebarControls, panel_inset};
use crate::chrome::{Action, Controls, TextEdit};
use hoop_domain::{CommentId, FrameId, Iteration, ProjectId, UserId};
use rune::{Env, Runtime};

#[test]
fn either_panel_uses_a_single_rail_at_every_width() {
    for w in [900., 1440.] {
        assert_eq!(panel_inset(w, None), 0.);
        assert_eq!(panel_inset(w, Some(Panel::Comments)), 344.);
        assert_eq!(panel_inset(w, Some(Panel::History)), 344.);
    }
}

#[test]
fn narrow_rail_leaves_room_to_switch_panels_without_hitting_back() {
    for panel in [Panel::Comments, Panel::History] {
        let switch_left = 400. - panel_inset(400., Some(panel)) - super::BAR_HEIGHT;
        let back_right = 16. + super::BAR_HEIGHT;
        assert!(switch_left >= back_right + 10.);
    }
}

struct State {
    tips: crate::tooltip::Tips,
    expanded: bool,
    solved: bool,
    removed: bool,
    focused: Option<FrameId>,
    edit: TextEdit,
}

impl Controls for State {
    fn tips(&mut self) -> &mut crate::tooltip::Tips {
        &mut self.tips
    }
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
    fn expand_comment(&mut self, id: CommentId) {
        assert_eq!(id, CommentId(12));
        self.expanded = !self.expanded;
    }
    fn solve_comment(&mut self, id: CommentId, solved: bool) {
        assert_eq!(id, CommentId(12));
        self.solved = solved;
    }
    fn remove_comment(&mut self, id: CommentId) {
        assert_eq!(id, CommentId(12));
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
            tips: Default::default(),
            expanded: false,
            solved: false,
            removed: false,
            focused: None,
            edit: TextEdit::new(""),
        },
        |state, cx| {
            let chrome = Chrome::new(true);
            let mut rows = vec![];
            if !state.removed {
                rows.push(ReviewRow {
                    frame: FRAME,
                    frame_name: "Cover",
                    body: "One\nTwo\nThree\nFour\nFive",
                    day: "12 Jun".into(),
                    time: "15:27".into(),
                    kind: ReviewKind::Comment {
                        id: CommentId(12),
                        iteration: Iteration(3),
                        solved: state.solved,
                        expanded: state.expanded,
                        author: Some((UserId(1), "Lou Reed", "LR")),
                    },
                });
            }
            state
                .tips
                .overlay(
                    crate::chrome::Page(chrome.panel::<State>(
                        Panel::Comments,
                        rows,
                        (316., 520.),
                        520.,
                    )),
                    chrome,
                    cx,
                    |_| Some(crate::tooltip::solve_label(state.solved).into()),
                )
                .into()
        },
        (316., 520.),
        Env::new(true, 1.),
    );
    rt.poll = Some(|s, now, tx| s.tips.tick(now, tx));
    rt.frame(0.);
    let elements = rt.elements();
    let list = elements
        .iter()
        .find(|e| e.key.as_deref() == Some("comment-list"))
        .ok_or("missing comment list")?;
    let time = elements
        .iter()
        .find(|e| e.text.as_deref() == Some("15:27"))
        .ok_or("missing comment time")?;
    let right = |[x, _, width, _]: [f32; 4]| x + width;
    assert!((right(time.rect) - right(list.rect)).abs() < 1.);

    assert!(elements.iter().any(|e| e.text.as_deref() == Some("v3")));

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
    assert!(rt.find("hoop-tip").is_none());
    rt.pointer_move(0., 0.);
    rt.frame(0.3);
    rt.pointer_move(x, y);
    rt.frame(0.016);
    assert!(rt.find("hoop-tip").is_none());
    rt.frame(0.45);
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("Mark as solved"))
    );
    let (x, y) = rt.find("comment-delete-12").ok_or("delete")?;
    rt.pointer_move(x, y);
    rt.frame(0.016);
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("Delete comment"))
    );
    rt.click("comment-solve-12");
    assert!(rt.state.solved);
    rt.click("comment-solve-12");
    assert!(!rt.state.solved);
    rt.click("comment-delete-12");
    assert!(rt.find("comment-12").is_none());
    Ok(())
}
