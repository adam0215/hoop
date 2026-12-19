use crate::typography as typeface;
use crate::{
    Surface,
    chrome::{Action, BUTTON_SIZE, Chrome, Controls, Page, label},
    corners,
    icons::Symbol,
};
use hoop_canvas::{Camera, ScreenPoint};
use rune::{Cursor, Live, Phase, ScrollSpec, col, el, row};

pub enum Gesture {
    Start,
    Drag(f64, f64),
    Pan(f64, f64),
    Zoom(ScreenPoint, f64),
}
pub trait Navigation: Controls {
    /// True if the existing overscan still covers the screen.
    fn navigate(&mut self, gesture: Gesture, size: (f32, f32)) -> bool;
}

const BAR_HEIGHT: f32 = BUTTON_SIZE + 2. * corners::CONTROL_INSET;

pub const PAD: f32 = 256.;
pub struct Motion {
    offset: Live<[f32; 2]>,
    scale: Live<f32>,
}

impl Default for Motion {
    fn default() -> Self {
        Self {
            offset: Live::new([0.; 2]),
            scale: Live::new(1.),
        }
    }
}
impl Motion {
    pub fn reset(&self) {
        self.offset.set([0.; 2]);
        self.scale.set(1.);
    }
    pub fn update(&self, base: Camera, current: Camera, (w, h): (f32, f32)) -> bool {
        let scale = (current.scale() / base.scale()) as f32;
        let start = current.to_screen(base.origin());
        let delta = [
            start.x as f32 + PAD * (1. - scale),
            start.y as f32 + PAD * (1. - scale),
        ];
        if !(0.8..=1.25).contains(&scale)
            || delta[0] > PAD
            || delta[1] > PAD
            || (w + PAD * 2.) * scale + delta[0] < w + PAD
            || (h + PAD * 2.) * scale + delta[1] < h + PAD
        {
            self.reset();
            return false;
        }
        self.scale.set(scale);
        self.offset.set(delta);
        true
    }
}

pub struct Board<'a> {
    pub name: &'a str,
    pub size: (f32, f32),
    pub motion: &'a Motion,
    pub sidebar: bool,
}

const PANEL_PAD: f32 = 18.;
const BUBBLE_X: f32 = 14.;
const MIN_BUBBLE_WIDTH: f32 = 176.;
const AVATAR_OVERLAP: f32 = 4.;
const CUTOUT_RADIUS: f32 = corners::AVATAR + 6.;

fn single_line_width(text_width: f32, available: f32) -> f32 {
    (text_width.ceil() + 2. * BUBBLE_X)
        .max(MIN_BUBBLE_WIDTH)
        .min(available)
}

pub struct CommentRow<'a> {
    pub frame_name: &'a str,
    pub body: &'a str,
    pub author: Option<(hoop_domain::UserId, &'a str, &'a str)>,
}

impl Chrome {
    fn comment(&self, comment: CommentRow<'_>, width: f32) -> rune::El {
        let (name, initials, (fill, ink)) = match comment.author {
            Some((id, name, initials)) => (name, initials, crate::accents::avatar(id, self.dark)),
            None => ("Unknown author", "?", (self.line, self.fg)),
        };
        let avatar = el()
            .size(2. * corners::AVATAR, 2. * corners::AVATAR)
            .radius(corners::AVATAR)
            .fill(fill)
            .center()
            .label(name.to_owned())
            .child(label(initials, typeface::TOOLBAR, ink));
        let header = row()
            .w_full()
            .pl(BUBBLE_X)
            .gap(10.)
            .center_y()
            .child(avatar)
            .child(
                label(comment.frame_name, typeface::CAPTION, self.muted)
                    .min_w(0.)
                    .grow(1.),
            );
        let limit = (width - 2. * BUBBLE_X).max(1.);
        let (natural, height) = rune::text::measure(comment.body, &[], typeface::BODY, Some(limit));
        let wrapped = height > typeface::BODY.line_height + 0.5;
        // Mask only the fill so Rune can cut the hole without a layer for the text.
        let background = el()
            .absolute(0., 0.)
            .w_full()
            .h_full()
            .fill(self.bg)
            .radius(corners::bubble(wrapped))
            .cutout_circle(
                [BUBBLE_X + corners::AVATAR, AVATAR_OVERLAP - corners::AVATAR],
                CUTOUT_RADIUS,
                CUTOUT_RADIUS,
            );
        let bubble = el()
            .mt(-AVATAR_OVERLAP)
            .w(if wrapped {
                width
            } else {
                single_line_width(natural, width)
            })
            .child(background)
            .child(
                rune::text(comment.body.to_owned())
                    .px(BUBBLE_X)
                    .py(corners::BUBBLE_PADDING)
                    .w_full()
                    .wrap()
                    .color(self.fg)
                    .font(typeface::BODY),
            );
        col().child(header).child(bubble)
    }

    pub fn board<'a, S: Navigation>(
        &self,
        b: Board<'_>,
        surface: Surface<'_>,
        comments: impl Iterator<Item = CommentRow<'a>>,
    ) -> Page {
        let (w, h) = b.size;
        let stage = el()
            .absolute(-PAD, -PAD)
            .size(w + 2. * PAD, h + 2. * PAD)
            .key("world")
            .origin(0., 0.)
            .live_scale(&b.motion.scale)
            .live_offset(&b.motion.offset)
            .child(surface.0.fill(rune::Color::TRANSPARENT));
        let mut root = el().w_full().h_full().fill(self.bg).clip_soft(0.);
        let field = el()
            .key("canvas")
            .absolute(0., 0.)
            .size(w, h)
            .cursor(Cursor::Grab)
            .on_drag(move |s: &mut S, d, tx| {
                let event = match d.phase {
                    Phase::Down => Gesture::Start,
                    Phase::Move | Phase::Up => Gesture::Drag(d.dx.into(), d.dy.into()),
                };
                if s.navigate(event, (w, h)) {
                    tx.live_only();
                }
            })
            .on_wheel(move |s: &mut S, e, tx| {
                let gesture = if e.mods.cmd || e.mods.ctrl {
                    Gesture::Zoom(
                        ScreenPoint {
                            x: e.x.into(),
                            y: e.y.into(),
                        },
                        (e.dy as f64 * 0.004).exp(),
                    )
                } else {
                    Gesture::Pan(e.dx.into(), e.dy.into())
                };
                if s.navigate(gesture, (w, h)) {
                    tx.live_only();
                }
                true
            })
            .on_magnify(move |s: &mut S, e, tx| {
                if s.navigate(
                    Gesture::Zoom(
                        ScreenPoint {
                            x: e.x.into(),
                            y: e.y.into(),
                        },
                        1. + e.delta as f64,
                    ),
                    (w, h),
                ) {
                    tx.live_only();
                }
                true
            })
            .child(stage);
        root = root.child(field);
        let rail = (w - 92.).min(316.);
        let mut right = w - 16.;
        if b.sidebar {
            let mut list = col()
                .key("comment-list")
                .scroll(ScrollSpec::default())
                .min_h(0.)
                .shrink()
                .gap(20.);
            let mut any = false;
            for comment in comments {
                any = true;
                list = list.child(self.comment(comment, (rail - 2. * PANEL_PAD).max(1.)));
            }
            if !any {
                list = list.child(label("No comments yet", typeface::CONTROL, self.muted));
            }
            let panel = col()
                .key("comments-panel")
                .focus_return("comments")
                .on_escape(|s: &mut S, _| s.act(Action::Comments))
                .absolute(right - rail, 16.)
                .size(rail, h - 32.)
                .padding(PANEL_PAD)
                .gap(24.)
                .radius(corners::PANEL)
                .fill(self.panel)
                .border(1., self.line)
                .child(
                    row()
                        .center_y()
                        .child(label("Comments", typeface::HEADING, self.fg).grow(1.))
                        .child(self.button::<S>(
                            "close-comments",
                            "Close comments",
                            Symbol::Close,
                            Action::Comments,
                        )),
                )
                .child(list);
            root = root.child(panel);
            right -= rail + 12.;
        } else {
            root = root.child(
                el().absolute(right - BAR_HEIGHT, 16.)
                    .size(BAR_HEIGHT, BAR_HEIGHT)
                    .center()
                    .radius(corners::FLOATING)
                    .fill(self.panel)
                    .border(1., self.line)
                    .child(self.button::<S>(
                        "comments",
                        "Comments",
                        Symbol::Comments,
                        Action::Comments,
                    )),
            );
            right -= BAR_HEIGHT + 10.;
        }
        let width = (right - 16.).min(324.);
        let bar = row()
            .absolute(16., 16.)
            .h(BAR_HEIGHT)
            .center_y()
            .gap(4.)
            .radius(corners::FLOATING)
            .fill(self.panel)
            .border(1., self.line)
            .px(corners::CONTROL_INSET)
            .child(self.button::<S>("back", "Back to projects", Symbol::Back, Action::Back));
        let bar = if width > 100. {
            bar.max_w(width)
                .child(label(b.name, typeface::BODY, self.fg).shrink().min_w(0.))
                .child(el().w(8.))
        } else {
            bar
        };
        Page(root.child(bar))
    }
}

#[cfg(test)]
mod tests {
    use super::single_line_width;

    #[test]
    fn short_comments_respect_the_minimum_and_the_panel_edges() {
        assert_eq!(single_line_width(12., 280.), 176.);
        assert_eq!(single_line_width(141., 280.), 176.);
        assert_eq!(single_line_width(12., 152.), 152.);
        assert_eq!(single_line_width(180., 280.), 208.);
    }
}
