use crate::controls::NamedButton;
use crate::spacing;
use crate::tooltip::Tooltip;
use crate::typography as typeface;
use crate::{
    Surface,
    chrome::{Action, BUTTON_SIZE, Chrome, Controls, Page, label},
    corners,
    icons::Symbol,
};
use hoop_canvas::{Camera, ScreenPoint};
use hoop_domain::{CommentId, CommitId, FrameId, Iteration, UserId};
use rune::{Cursor, Live, ScrollSpec, col, el, row};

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
const TITLE_LEFT: f32 = spacing::SECTION;
pub(crate) const BACK_CENTER: f32 = TITLE_LEFT + BAR_HEIGHT / 2.;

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
    pub hidden: bool,
    pub following: bool,
    pub name: &'a str,
    pub size: (f32, f32),
    pub thread: Option<ThreadView<'a>>,
    pub motion: &'a Motion,
    pub panel: Option<Panel>,
    pub space: bool,
}

const PANEL_PAD: f32 = spacing::PANEL_INSET;
const BUBBLE_X: f32 = spacing::COMMENT_INSET;
const MIN_BUBBLE_WIDTH: f32 = 176.;
pub(crate) mod notch;
mod review;
const AVATAR_OVERLAP: f32 = 4.;
mod review_row;
mod threads;
pub use review::SidebarControls;
pub use threads::{Choice, DeliveryWarning, ThreadView};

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
        id: CommentId,
        iteration: Iteration,
        solved: bool,
        expanded: bool,
        author: Option<(UserId, &'a str, &'a str)>,
    },
    Revision {
        commit: CommitId,
        iteration: Iteration,
        current: bool,
        available: bool,
    },
}

#[derive(Default)]
pub struct Reviews<'a> {
    pub comments: Vec<ReviewRow<'a>>,
    pub log: Vec<ReviewRow<'a>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Panel {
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
            Self::History => "Version history",
        }
    }
}

fn rail(w: f32) -> f32 {
    // Keep Back and the alternate panel button accessible beside the rail.
    let reserved = 2. * BAR_HEIGHT + 2. * 16. + 2. * 12.;
    (w - reserved).clamp(1., 316.)
}

/// The same inset is used for camera fitting, comment anchors and panel layout.
pub fn panel_inset(w: f32, panel: Option<Panel>) -> f32 {
    if panel.is_some() {
        rail(w) + 12. + 16.
    } else {
        0.
    }
}

impl Chrome {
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
        .button(title.clone(), move |s: &mut S| panel.toggle(s))
        .tip::<S>(title, rune::Side::Bottom)
        .cursor(Cursor::Pointer)
        .size(BUTTON_SIZE, BUTTON_SIZE)
        .radius(corners::CONTROL)
        .hover_fill(self.hover)
        .center()
        .child(symbol.draw(18., self.fg))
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
            .gap(if panel == Panel::History {
                spacing::STANDARD
            } else {
                spacing::SECTION
            });
        let mut day = None;
        for item in items {
            if day.as_ref() != Some(&item.day) {
                list = list.child(
                    row()
                        .w_full()
                        .gap(spacing::ROOMY)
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
                    Panel::History => "No versions yet",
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
            .gap(spacing::SECTION)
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

    pub fn board<S: crate::gestures::Interaction + crate::live::LiveControls>(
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
            .child(rune::El::from(surface).fill(rune::Color::TRANSPARENT));
        let mut root = el()
            .w_full()
            .h_full()
            .fill(self.bg)
            .clip_soft(corners::SQUARE);
        let field = crate::gestures::field::<S>(b.size, self.dark, b.space, stage);
        root = root.child(field);
        if b.hidden {
            return Page(root);
        }
        let mut right = w - 16.;
        let mut buttons = row()
            .key("panel-buttons")
            .gap(spacing::TIGHT)
            .center_y()
            .h(BAR_HEIGHT)
            .px(corners::CONTROL_INSET)
            .radius(corners::FLOATING)
            .fill(self.panel)
            .border(1., self.line);
        for (panel, rows) in [
            (Panel::Comments, reviews.comments),
            (Panel::History, reviews.log),
        ] {
            if b.panel == Some(panel) {
                root = root.child(
                    self.panel::<S>(panel, rows, b.size, h - 32. - crate::tabs::HEIGHT)
                        .absolute(right - rail(w), 16. + crate::tabs::HEIGHT),
                );
                right = w - panel_inset(w, b.panel);
            } else {
                buttons = buttons.child(self.panel_button::<S>(panel, false));
            }
        }
        let button_width = if b.panel.is_none() {
            BAR_HEIGHT + BUTTON_SIZE + 4.
        } else {
            BAR_HEIGHT
        };
        root = root.child(
            buttons
                .absolute(right - button_width, 16. + crate::tabs::HEIGHT)
                .w(button_width),
        );
        right -= button_width + 10.;
        // Keep the link button stationary when a status or review action appears.
        let width = right - TITLE_LEFT;
        let follow_width = BUTTON_SIZE + 4.;
        let compact = width < 400. + follow_width;
        let connection = b.thread.as_ref().filter(|_| width > 168.);
        let bar = row()
            .key("project-title")
            .absolute(TITLE_LEFT, 16. + crate::tabs::HEIGHT)
            .h(BAR_HEIGHT)
            .center_y()
            .gap(spacing::TIGHT)
            .radius(corners::FLOATING)
            .fill(self.panel)
            .border(1., self.line)
            .px(corners::CONTROL_INSET)
            .child(self.button::<S>("back", "Back to projects", Symbol::Back, Action::Back));
        let controls = if connection.is_some() {
            let review = if compact { BUTTON_SIZE + 9. } else { 176. };
            BAR_HEIGHT + 20. + BUTTON_SIZE + review + follow_width
        } else {
            BAR_HEIGHT + 16. + follow_width
        };
        let mut bar = bar;
        if width > controls + 24. {
            let title = label(b.name, typeface::BODY, self.fg)
                .max_w((width - controls).min(332.))
                .key("canvas-project-name")
                .tip_if_cut::<S>(b.name, typeface::BODY);
            bar = bar.child(title).child(el().w(8.));
        }
        if width >= BAR_HEIGHT + follow_width {
            let follow = self.follow_button::<S>(b.following);
            bar = bar.child(if let Some(view) = connection {
                self.connection::<S>(view, compact, follow)
            } else {
                follow
            });
        }
        root = root.child(bar);
        if let Some(view) = &b.thread
            && let Some(choices) = view.menu
        {
            root = root.child(self.thread_menu::<S>(view, choices, b.size));
        }
        Page(root)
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
