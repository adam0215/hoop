use super::*;
use hoop_canvas::ScreenPoint;
use rune::{Env, KeyEvent, Mods, Runtime};

#[derive(Default)]
struct State {
    tips: crate::tooltip::Tips,
    edit: TextEdit,
    submitted: bool,
    hovered: bool,
}
impl Compose for State {
    fn draft(&mut self) -> &mut TextEdit {
        &mut self.edit
    }
    fn submit(&mut self) {
        self.submitted = true;
    }
    fn cancel(&mut self) {}
    fn hover_pin(&mut self, _: CommentId, inside: bool) {
        self.hovered = inside;
    }
}

#[test]
fn editor_focus_multiline_resize_and_submission() {
    let size = (680., 420.);
    let mut rt = Runtime::new(
        State::default(),
        move |s, cx| {
            let rect = ScreenRect {
                origin: ScreenPoint { x: 620., y: 390. },
                width: 0.,
                height: 0.,
            };
            Chrome::new(true)
                .compose::<State>(
                    Page(el().w_full().h_full()),
                    rect,
                    cx.window_size(),
                    Some(&s.edit),
                    UserId(1),
                )
                .into()
        },
        size,
        Env::new(true, 1.),
    );
    let height = |r: &Runtime<State>| {
        r.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("comment-input") && e.focused)
            .map(|e| e.rect[3])
    };
    let key = |key, shift| KeyEvent {
        key,
        mods: Mods {
            shift,
            ..Mods::default()
        },
    };
    rt.frame(0.);
    assert_eq!(height(&rt), Some(2. * ty::BODY.line_height));
    for part in ["A", "B", "C"] {
        rt.key(key(Key::Text(part.into()), false));
        if part != "C" {
            rt.key(key(Key::Enter, true));
        }
        rt.frame(0.016);
    }
    assert_eq!(rt.state.edit.text, "A\nB\nC");
    assert!(!rt.state.submitted);
    for _ in 0..30 {
        rt.frame(0.016);
    }
    assert_eq!(height(&rt), Some(3. * ty::BODY.line_height));
    rt.key(key(Key::Enter, false));
    rt.frame(0.016);
    assert!(rt.state.submitted);
}
impl crate::chrome::Controls for State {
    fn tips(&mut self) -> &mut crate::tooltip::Tips {
        &mut self.tips
    }
    fn act(&mut self, _: crate::chrome::Action) {}
    fn search(&mut self) -> &mut TextEdit {
        &mut self.edit
    }
    fn name(&mut self) -> &mut TextEdit {
        &mut self.edit
    }
}
impl SidebarControls for State {
    fn toggle_history(&mut self) {}
    fn review_frame(&mut self, _: hoop_domain::FrameId, _: (f32, f32)) {}
    fn expand_comment(&mut self, _: CommentId) {}
    fn solve_comment(&mut self, _: CommentId, _: bool) {
        self.submitted = true;
    }
    fn remove_comment(&mut self, _: CommentId) {}
}
#[test]
fn pin_stays_open_for_actions_and_retracts_on_leave() -> Result<(), &'static str> {
    for dark in [false, true] {
        check_pin(dark)?;
    }
    Ok(())
}

fn check_pin(dark: bool) -> Result<(), &'static str> {
    let size = (680., 420.);
    let mut rt = Runtime::new(
        State::default(),
        |s, cx| {
            let dark = cx.system_dark();
            let theme = crate::Theme::new(dark);
            let size = (680., 420.);
            let rect = ScreenRect {
                origin: ScreenPoint { x: 250., y: 180. },
                width: 0.,
                height: 0.,
            };
            Chrome::new(dark)
                .pin::<State>(
                    theme.surface(),
                    Pin {
                        id: CommentId(1),
                        author: Some((UserId(1), "Ada Lovelace", "AL")),
                        text: "A little more contrast?",
                        stage: rect,
                        expanded: s.hovered.then(|| Expanded {
                            when: "March 3, 10.00".into(),
                            screen: rect,
                            size,
                            scale: 1.,
                        }),
                    },
                )
                .into()
        },
        size,
        Env::new(dark, 1.),
    );
    let settle = |rt: &mut Runtime<State>| {
        for _ in 0..30 {
            rt.frame(0.016);
        }
    };
    settle(&mut rt);
    rt.pointer_move(250., 180.);
    settle(&mut rt);
    assert!(rt.state.hovered);
    assert!(rt.find("pin-card-1").is_some());
    let (mut last_x, center_y) = rt.find("pin-author-1").ok_or("missing author")?;
    for key in ["pin-when-1", "overlay-solve-1", "overlay-delete-1"] {
        let (x, y) = rt.find(key).ok_or("missing header element")?;
        assert!(
            x > last_x && (y - center_y).abs() <= 0.5,
            "{key}: {x}, {y} vs {last_x}, {center_y}"
        );
        last_x = x;
    }
    rt.pointer_move(300., 194.);
    settle(&mut rt);
    assert!(rt.state.hovered);
    rt.click("overlay-solve-1");
    settle(&mut rt);
    assert!(rt.state.submitted);
    rt.pointer_move(60., 80.);
    settle(&mut rt);
    assert!(!rt.state.hovered);
    assert!(rt.find("pin-card-1").is_none());
    Ok(())
}
