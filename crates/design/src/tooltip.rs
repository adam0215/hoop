//! A single window-level tooltip. Rune owns hover cancellation, positioning
//! and edge flipping. The pointer overlaps the card to avoid a hairline seam.
use crate::{
    chrome::{Chrome, Controls, Page},
    corners, typography,
};
use hoop_domain::{CommentId, FrameId, ProjectId};
use rune::{Align, Cx, El, Path, Shape, Side, el, text};

/// Labels that can change under a stationary pointer.
#[derive(Clone, Copy)]
pub enum Subject {
    Thread(ProjectId),
    Ask(ProjectId),
    Favorite(FrameId),
    Solve(CommentId),
}

pub fn favorite_label(favorite: bool) -> &'static str {
    if favorite {
        "Remove favorite"
    } else {
        "Favorite"
    }
}

pub fn solve_label(solved: bool) -> &'static str {
    if solved {
        "Reopen comment"
    } else {
        "Mark as solved"
    }
}

#[derive(Default)]
pub struct Tips {
    active: Option<Tip>,
    pending: Option<(Tip, f64)>,
    warm_until: f64,
}

struct Tip {
    key: String,
    content: Content,
    side: Side,
}

#[derive(Clone)]
pub(crate) enum Content {
    Text(String),
    Truncated(String, rune::TextStyle),
    Live(Subject),
}

impl Tips {
    pub fn clear(&mut self) -> bool {
        self.pending = None;
        self.active.take().is_some()
    }

    pub fn tick(&mut self, now: f64, tx: &mut rune::Tx) -> bool {
        if self.pending.as_ref().is_some_and(|(_, due)| now >= *due) {
            self.active = self
                .pending
                .take()
                .map(|(tip, _)| tip)
                .filter(|tip| tx.is_hovered(&tip.key));
            tx.instant();
            return self.active.is_some();
        }
        false
    }

    fn enter(&mut self, tip: Tip, tx: &mut rune::Tx) {
        let now = tx.clock();
        if self.active.is_some() || now < self.warm_until {
            self.active = Some(tip);
            self.pending = None;
            tx.instant();
        } else {
            let due = now + 0.38;
            self.pending = Some((tip, due));
            tx.wake_at(due);
        }
    }

    fn leave(&mut self, key: &str, now: f64) {
        if self.pending.as_ref().is_some_and(|(t, _)| t.key == key) {
            self.pending = None;
        }
        if self.active.as_ref().is_some_and(|t| t.key == key) {
            self.active = None;
            self.warm_until = now + 0.35;
        }
    }

    pub fn overlay<S>(
        &self,
        page: Page,
        chrome: Chrome,
        cx: &Cx<S>,
        resolve: impl FnOnce(Subject) -> Option<String>,
    ) -> Page {
        let Some(tip) = &self.active else { return page };
        let Some([x, _, w, _]) = cx.window_layout(&tip.key) else {
            return page;
        };
        let live;
        let title = match &tip.content {
            Content::Live(subject) => {
                let Some(title) = resolve(*subject) else {
                    return page;
                };
                live = title;
                &live
            }
            Content::Truncated(title, style)
                if rune::text::measure(title, &[], *style, None).0 <= w + 0.5 =>
            {
                return page;
            }
            Content::Text(title) | Content::Truncated(title, _) => title,
        };
        let limit = (cx.window_size().0 - 34.).clamp(1., 282.);
        let (width, height) = rune::text::measure(title, &[], typography::CAPTION, Some(limit));
        let width = width.ceil().clamp(16., limit.max(16.)) + 18.;
        let height = height.ceil() + 10.;
        let above = cx.anchor_placement("hoop-tip").map_or(tip.side, |p| p.0) == Side::Top;
        let mid = x + w * 0.5;
        let left = (mid - width * 0.5).clamp(8., (cx.window_size().0 - width - 8.).max(8.));
        let center = (mid - left).clamp(14., width - 14.);
        let point = |dx: f32, dy: f32| [center + dx, if above { height + dy } else { -dy }];
        let arrow = Path::new()
            .move_to(point(-6., -1.))
            .line_to(point(-0.9, 4.1))
            .cubic_to(point(-0.4, 4.6), point(0.4, 4.6), point(0.9, 4.1))
            .line_to(point(6., -1.))
            .close();
        let card = el()
            .key("hoop-tip")
            .role("tooltip")
            .label(title.clone())
            .anchored(tip.key.clone(), tip.side, Align::Center, 10.)
            .anchored_unscaled()
            .size(width, height)
            .radius(corners::CONTROL)
            .fill(chrome.fg)
            .shape(Shape::new().fill_path(&arrow, chrome.fg))
            .center()
            .inert()
            .child(
                text(title.clone())
                    .w(width - 18.)
                    .wrap()
                    .font(typography::CAPTION)
                    .color(chrome.bg),
            );
        Page(page.0.child(card))
    }
}

pub(crate) trait Tooltip: Sized {
    fn tip<S: Controls>(self, title: impl Into<String>, side: Side) -> El {
        self.tooltip::<S>(Content::Text(title.into()), side)
    }

    fn live_tip<S: Controls>(self, subject: Subject, side: Side) -> El {
        self.tooltip::<S>(Content::Live(subject), side)
    }

    fn tip_if_cut<S: Controls>(self, title: &str, style: rune::TextStyle) -> El {
        self.tooltip::<S>(Content::Truncated(title.to_owned(), style), Side::Bottom)
    }

    fn tooltip<S: Controls>(self, content: Content, side: Side) -> El;
}

impl Tooltip for El {
    fn tooltip<S: Controls>(self, content: Content, side: Side) -> El {
        let Some(key) = self.key_ref().map(str::to_owned) else {
            return self;
        };
        let pressed = key.clone();
        self.on_pressing_change(move |s: &mut S, down, tx| {
            if down {
                s.tips().leave(&pressed, tx.clock());
            }
        })
        .on_hover_change(move |s: &mut S, inside, tx| {
            if !inside {
                s.tips().leave(&key, tx.clock());
                return;
            }
            let tip = Tip {
                key: key.clone(),
                content: content.clone(),
                side,
            };
            if let Content::Truncated(title, style) = &content {
                let width = rune::text::measure(title, &[], *style, None).0;
                tx.read_layout(key.clone(), move |s: &mut S, rect, tx| {
                    if rect.is_some_and(|r| width > r[2] + 0.5) {
                        s.tips().enter(tip, tx);
                    }
                });
            } else {
                s.tips().enter(tip, tx);
            }
        })
    }
}
