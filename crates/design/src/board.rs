use crate::typography as typeface;
use crate::{
    Surface,
    chrome::{Action, BUTTON_SIZE, Chrome, Controls, Page, label},
    corners,
    icons::Symbol,
};
use hoop_canvas::{Camera, ScreenPoint};
use hoop_domain::{FrameId, UserId};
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
    pub history: bool,
}

const PANEL_PAD: f32 = 18.;
const BUBBLE_X: f32 = 14.;
const MIN_BUBBLE_WIDTH: f32 = 176.;
const AVATAR_OVERLAP: f32 = 4.;
mod notch;
mod review;
pub use review::SidebarControls;

fn single_line_width(text_width: f32, available: f32) -> f32 {
    (text_width.ceil() + 2. * BUBBLE_X)
        .max(MIN_BUBBLE_WIDTH)
        .min(available)
}

pub struct ReviewRow<'a> {
    pub frame: FrameId,
    pub frame_name: &'a str,
    pub body: &'a str,
    pub day: String,
    pub time: String,
    pub kind: ReviewKind<'a>,
}

pub enum ReviewKind<'a> {
    Comment {
        id: u64,
        solved: bool,
        expanded: bool,
        author: Option<(UserId, &'a str, &'a str)>,
    },
    Revision {
        commit: u64,
        iteration: u64,
    },
}

#[derive(Default)]
pub struct Reviews<'a> {
    pub comments: Vec<ReviewRow<'a>>,
    pub log: Vec<ReviewRow<'a>>,
}

#[derive(Clone, Copy)]
enum Panel {
    Comments,
    History,
}

impl Panel {
    fn toggle<S: SidebarControls>(self, s: &mut S) {
        match self {
            Self::Comments => s.act(Action::Comments),
            Self::History => s.toggle_history(),
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::Comments => "comments",
            Self::History => "history",
        }
    }
    fn heading(self) -> &'static str {
        match self {
            Self::Comments => "Comments",
            Self::History => "Activity",
        }
    }
}

fn rail(w: f32) -> f32 {
    (w - 92.).clamp(1., 316.)
}
fn stacked(w: f32) -> bool {
    w < 1050.
}

/// The same inset is used for camera fitting, comment anchors and panel layout.
pub fn panel_inset(w: f32, comments: bool, history: bool) -> f32 {
    let count = if comments && history && !stacked(w) {
        2.
    } else if comments || history {
        1.
    } else {
        return 0.;
    };
    count * (rail(w) + 12.) + 16.
}

impl Chrome {
    fn review<S: SidebarControls>(
        &self,
        item: ReviewRow<'_>,
        width: f32,
        size: (f32, f32),
    ) -> rune::El {
        let frame = item.frame;
        let focus = move |s: &mut S| s.review_frame(frame, size);
        let time = label(&item.time, typeface::METADATA, self.muted);
        let (id, solved, expanded, author) = match item.kind {
            ReviewKind::Comment {
                id,
                solved,
                expanded,
                author,
            } => (id, solved, expanded, author),
            ReviewKind::Revision { iteration, commit } => {
                let name = label(item.frame_name, typeface::BODY, self.fg)
                    .min_w(0.)
                    .grow(1.);
                return col()
                    .key(format!("revision-{commit}-{}", frame.number))
                    .label(format!("Go to {}, iteration {iteration}", item.frame_name))
                    .role("button")
                    .focusable(true)
                    .cursor(Cursor::Pointer)
                    .w_full()
                    .padding(12.)
                    .gap(6.)
                    .fill(self.bg)
                    .radius(corners::FLOATING)
                    .hover_fill(self.hover)
                    .on_press(focus)
                    .child(row().w_full().center_y().gap(8.).child(name).child(time))
                    .child(label(
                        &format!("Iteration {iteration}"),
                        typeface::TOOLBAR,
                        self.muted,
                    ))
                    .child(
                        rune::text(item.body.to_owned())
                            .font(typeface::MENU)
                            .color(self.muted)
                            .w_full()
                            .wrap()
                            .max_lines(3),
                    );
            }
        };
        let (name, initials, (fill, ink)) = match author {
            Some((user, name, initials)) => {
                (name, initials, crate::accents::avatar(user, self.dark))
            }
            None => ("Unknown author", "?", (self.line, self.fg)),
        };
        let avatar = el()
            .size(2. * corners::AVATAR, 2. * corners::AVATAR)
            .radius(corners::AVATAR)
            .fill(fill)
            .center()
            .label(name.to_owned())
            .help(name)
            .help_above()
            .child(label(initials, typeface::TOOLBAR, ink));
        let header = row()
            .w_full()
            .pl(BUBBLE_X)
            .gap(8.)
            .center_y()
            .child(avatar)
            .child(
                label(item.frame_name, typeface::CAPTION, self.muted)
                    .key(format!("comment-frame-{id}"))
                    .min_w(0.)
                    .grow(1.)
                    .role("button")
                    .label(format!("Go to {}", item.frame_name))
                    .focusable(true)
                    .cursor(Cursor::Pointer)
                    .help_when_truncated(item.frame_name)
                    .on_press(focus),
            )
            .child(time)
            .child(
                self.review_actions::<S>(id, solved, false)
                    .group_opacity(0., 1.),
            );

        let limit = (width - 2. * BUBBLE_X).max(1.);
        let (natural, height) = rune::text::measure(item.body, &[], typeface::BODY, Some(limit));
        let leading = typeface::BODY.line_height;
        let wrapped = height > leading + 0.5;
        let long = height > leading * 3. + 0.5;
        let width = if wrapped {
            width
        } else {
            single_line_width(natural, width)
        };
        let height = if !expanded && long {
            leading * 3.
        } else {
            height
        };
        let background = notch::background(
            width,
            height + 2. * corners::BUBBLE_PADDING,
            corners::bubble(wrapped),
            self.bg,
        );
        let mut bubble = el()
            .key(format!("comment-{id}"))
            .mt(-AVATAR_OVERLAP)
            .w(width)
            .child(background)
            .child(
                rune::text(item.body.to_owned())
                    .px(BUBBLE_X)
                    .py(corners::BUBBLE_PADDING)
                    .w_full()
                    .wrap()
                    .max_lines(if expanded { 0 } else { 3 })
                    .color(if solved { self.muted } else { self.fg })
                    .font(typeface::BODY),
            );
        if long {
            bubble = bubble
                .role("button")
                .label(if expanded {
                    "Collapse comment"
                } else {
                    "Expand comment"
                })
                .focusable(true)
                .cursor(review::expand_cursor(expanded))
                .on_press(move |s: &mut S| s.expand_comment(id));
        }
        let mut card = col().w_full().hover_group().child(header).child(bubble);
        if solved {
            card = card.child(
                row()
                    .pl(BUBBLE_X)
                    .mt(5.)
                    .center_y()
                    .gap(4.)
                    .child(Symbol::Selected.draw(14., self.muted))
                    .child(label("Solved", typeface::METADATA, self.muted)),
            );
        }
        card
    }

    fn panel_button<S: SidebarControls>(&self, panel: Panel, open: bool) -> rune::El {
        let key = panel.key();
        let symbol = match (panel, open) {
            (_, true) => Symbol::Close,
            (Panel::Comments, false) => Symbol::Comments,
            (Panel::History, false) => Symbol::History,
        };
        let title = if open {
            format!("Close {}", panel.heading().to_lowercase())
        } else {
            panel.heading().to_owned()
        };
        el().key(if open {
            format!("close-{key}")
        } else {
            key.to_owned()
        })
        .role("button")
        .label(title.clone())
        .help(title)
        .focusable(true)
        .cursor(Cursor::Pointer)
        .size(BUTTON_SIZE, BUTTON_SIZE)
        .radius(corners::CONTROL)
        .hover_fill(self.hover)
        .center()
        .child(symbol.draw(18., self.fg))
        .on_press(move |s: &mut S| panel.toggle(s))
    }

    fn panel<S: SidebarControls>(
        &self,
        panel: Panel,
        items: Vec<ReviewRow<'_>>,
        size: (f32, f32),
        height: f32,
    ) -> rune::El {
        let width = rail(size.0);
        let mut list = col()
            .key(match panel {
                Panel::Comments => "comment-list",
                Panel::History => "activity-list",
            })
            .w_full()
            .scroll(ScrollSpec::default())
            .min_h(0.)
            .shrink()
            .gap(16.);
        let mut day = None;
        for item in items {
            if day.as_ref() != Some(&item.day) {
                list = list.child(
                    row()
                        .w_full()
                        .gap(10.)
                        .center_y()
                        .child(label(&item.day, typeface::METADATA, self.muted))
                        .child(el().grow(1.).h(1.).fill(self.line)),
                );
                day = Some(item.day.clone());
            }
            list = list.child(self.review::<S>(item, (width - 2. * PANEL_PAD).max(1.), size));
        }
        if day.is_none() {
            list = list.child(label(
                match panel {
                    Panel::Comments => "No comments yet",
                    Panel::History => "No changes yet",
                },
                typeface::CONTROL,
                self.muted,
            ));
        }
        col()
            .key(format!("{}-panel", panel.key()))
            .focus_return(panel.key())
            .on_escape(move |s: &mut S, _| panel.toggle(s))
            .size(width, height)
            .padding(PANEL_PAD)
            .gap(16.)
            .radius(corners::PANEL)
            .fill(self.panel)
            .border(1., self.line)
            .hit()
            .on_hover(|_: &mut S| {})
            .child(
                row()
                    .center_y()
                    .child(label(panel.heading(), typeface::HEADING, self.fg).grow(1.))
                    .child(self.panel_button::<S>(panel, true)),
            )
            .child(list)
    }

    pub fn board<S: Navigation + SidebarControls>(
        &self,
        b: Board<'_>,
        surface: Surface<'_>,
        reviews: Reviews<'_>,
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
        let stack = b.sidebar && b.history && stacked(w);
        let height = if stack { (h - 44.) * 0.5 } else { h - 32. };
        let mut right = w - 16.;
        let mut y = 16.;
        let mut buttons = row()
            .gap(4.)
            .center_y()
            .h(BAR_HEIGHT)
            .px(corners::CONTROL_INSET)
            .radius(corners::FLOATING)
            .fill(self.panel)
            .border(1., self.line);
        for (panel, open, rows) in [
            (Panel::Comments, b.sidebar, reviews.comments),
            (Panel::History, b.history, reviews.log),
        ] {
            if open {
                root = root.child(
                    self.panel::<S>(panel, rows, b.size, height)
                        .absolute(right - rail(w), y),
                );
                if stack {
                    y += height + 12.;
                } else {
                    right -= rail(w) + 12.;
                }
            } else {
                buttons = buttons.child(self.panel_button::<S>(panel, false));
            }
        }
        if stack {
            right -= rail(w) + 12.;
        }
        if !b.sidebar || !b.history {
            let button_width = if !b.sidebar && !b.history {
                BAR_HEIGHT + BUTTON_SIZE + 4.
            } else {
                BAR_HEIGHT
            };
            root = root.child(buttons.absolute(right - button_width, 16.).w(button_width));
            right -= button_width + 10.;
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
mod width_tests {
    use super::single_line_width;

    #[test]
    fn short_comments_respect_the_minimum_and_the_panel_edges() {
        assert_eq!(single_line_width(12., 280.), 176.);
        assert_eq!(single_line_width(141., 280.), 176.);
        assert_eq!(single_line_width(12., 152.), 152.);
        assert_eq!(single_line_width(180., 280.), 208.);
    }
}

#[cfg(test)]
mod tests;
