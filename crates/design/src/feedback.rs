//! Frame feedback uses a native cursor and shared, screen-space placement for drafts and pins.
use crate::spacing;
use crate::tooltip::Tooltip;
use crate::{
    Surface, accents,
    board::SidebarControls,
    chrome::{Chrome, Page, label},
    corners,
    icons::Symbol,
    typography as ty,
};
use hoop_canvas::ScreenRect;
use hoop_domain::{CommentId, UserId};
use rune::{
    Color, Cursor, CursorImage, El, Key, ScrollSpec, Spring, TextEdit, Transition, col, el, row,
    text, text_input,
};
use std::sync::LazyLock;

/// 2x artwork, with the hot spot exactly at the tail. A thin contrasting edge
/// keeps a white cursor legible over light artwork in dark mode (and vice versa).
pub fn cursor(dark: bool, active: bool) -> Cursor {
    static CURSORS: LazyLock<[Cursor; 4]> = LazyLock::new(|| {
        std::array::from_fn(|i| {
            let ink = if i & 2 == 2 { 255 } else { 30 };
            let alpha = if i & 1 == 1 { 255 } else { 112 };
            let mut pixels = Vec::with_capacity(48 * 48 * 4);
            for y in 0..48 {
                for x in 0..48 {
                    let x = x as f32 + 0.5;
                    let y = y as f32 + 0.5;
                    let inside = |r: f32| {
                        let dx = (x - 24.) / (20. + r);
                        let dy = (y - 21.) / (17. + r);
                        dx * dx + dy * dy <= 1.
                            || (y >= 29.
                                && x >= 9. - r - (y - 30.) * 0.25
                                && x <= 6. + r + (43. - y) * 1.3
                                && y <= 43. + r)
                    };
                    let (v, a) = if inside(0.) {
                        (ink, alpha)
                    } else if inside(2.) {
                        (255 - ink, alpha / 4 * 3)
                    } else {
                        (0, 0)
                    };
                    pixels.extend_from_slice(&[v, v, v, a]);
                }
            }
            CursorImage::rgba(48, 48, &pixels, [6, 43], 2.)
                .map(Cursor::Image)
                .unwrap_or(Cursor::Crosshair)
        })
    });
    CURSORS[usize::from(dark) * 2 + usize::from(active)]
}

pub trait Compose: 'static {
    fn draft(&mut self) -> &mut TextEdit;
    fn cancel(&mut self);
    fn submit(&mut self);
    fn hover_pin(&mut self, id: CommentId, inside: bool);
}

const HEADER: f32 = crate::tabs::HEIGHT + 74.;
const EDGE: f32 = spacing::ROOMY;
const INSET: f32 = spacing::ROW_INSET;

fn place(r: ScreenRect, (w, h): (f32, f32), (pw, ph): (f32, f32), gap: f32) -> (f32, f32) {
    let (x, y) = (r.origin.x as f32, r.origin.y as f32);
    let (right, bottom) = (x + r.width as f32 + gap, y + r.height as f32 + gap);
    let (left, top) = (x - gap - pw, y - gap - ph);
    let xmax = (w - pw - EDGE).max(EDGE);
    let ymin = HEADER.min(h - ph - EDGE).max(crate::tabs::HEIGHT + EDGE);
    let ymax = (h - ph - EDGE).max(ymin);
    let (px, py) = if right <= xmax {
        (right, y)
    } else if left >= EDGE {
        (left, y)
    } else if bottom <= ymax {
        (x, bottom)
    } else if top >= ymin {
        (x, top)
    } else {
        (right, y)
    };
    (px.clamp(EDGE, xmax), py.clamp(ymin, ymax))
}

fn selection(r: ScreenRect, ink: Color) -> El {
    el().absolute(r.origin.x as f32, r.origin.y as f32)
        .size(r.width as f32, r.height as f32)
        .fill(ink.alpha(0.16))
        .border(1.5, ink)
}

impl Chrome {
    pub fn compose<S: Compose>(
        &self,
        page: Page,
        rect: ScreenRect,
        size: (f32, f32),
        field: Option<&TextEdit>,
        user: UserId,
    ) -> Page {
        let (accent, contrast) = accents::avatar(user, self.dark);
        let mut layer = page.0;
        if rect.width > 0. {
            layer = layer.child(selection(rect, contrast).key("draft-area"));
        } else if field.is_some() {
            layer = layer.child(
                el().absolute(rect.origin.x as f32 - 5., rect.origin.y as f32 - 5.)
                    .size(10., 10.)
                    .radius(corners::AVATAR)
                    .fill(accent)
                    .border(2., contrast),
            );
        }
        let Some(edit) = field else {
            return Page(layer);
        };
        let width = (size.0 - 2. * EDGE).clamp(2. * INSET + 1., 262.);
        let inner = width - 2. * INSET;
        let (_, height) = rune::text::measure(&edit.text, &[], ty::BODY, Some(inner));
        let height = height
            .ceil()
            .max(ty::BODY.line_height * 2.)
            .min((size.1 - crate::tabs::HEIGHT - 2. * (EDGE + INSET)).max(1.));
        let h = height + 2. * INSET;
        let (x, y) = place(rect, size, (width, h), spacing::ROOMY);
        let input = text_input(edit, ty::BODY)
            .key("comment-input")
            .label("Add comment")
            .autofocus()
            .size(inner, height)
            .wrap()
            .color(self.fg)
            .placeholder("Add a comment…", self.muted)
            .on_edit(S::draft)
            .on_key_preview(|s: &mut S, e, _| {
                if e.key == Key::Enter && !e.mods.shift {
                    s.submit();
                    true
                } else {
                    false
                }
            })
            .on_submit(|s: &mut S, _| s.submit());
        Page(
            layer.child(
                el().absolute(x, y)
                    .size(width, h)
                    .padding(INSET)
                    .key("comment-composer")
                    .role("dialog")
                    .label("New comment")
                    .modal(true, |s: &mut S| s.cancel())
                    .on_escape(|s: &mut S, _| s.cancel())
                    .radius(corners::FLOATING)
                    .fill(self.panel)
                    .border(1., self.line)
                    .child(input),
            ),
        )
    }
}

pub struct Pin<'a> {
    pub id: CommentId,
    pub author: Option<(UserId, &'a str, &'a str)>,
    pub text: &'a str,
    pub stage: ScreenRect,
    pub expanded: Option<Expanded>,
}

pub struct Expanded {
    pub when: String,
    pub screen: ScreenRect,
    pub size: (f32, f32),
    pub scale: f32,
}

fn reveal(node: El) -> El {
    let motion = Spring::new(0.13, 0.);
    node.transition(Transition::scale(0.78).combined(Transition::opacity()))
        .transition_motion(motion, motion)
}

impl Chrome {
    pub fn pin<'a, S: SidebarControls + Compose>(
        &self,
        surface: Surface<'a>,
        pin: Pin<'_>,
    ) -> Surface<'a> {
        let id = pin.id;
        let (name, initials, (fill, ink)) = match pin.author {
            Some((user, name, initials)) => (name, initials, accents::avatar(user, self.dark)),
            None => ("Unknown author", "?", (self.panel, self.fg)),
        };
        let mut world = surface.world;
        let r = pin.stage;
        let radius = corners::AVATAR;
        let mut badge = el()
            .absolute(r.origin.x as f32 - radius, r.origin.y as f32 - radius)
            .size(2. * radius, 2. * radius)
            .center()
            .key(format!("pin-{id}"))
            .label(format!("{name}: {}", pin.text))
            .cursor(Cursor::Default)
            .hit()
            .on_hover_change(move |s: &mut S, inside, _| s.hover_pin(id, inside));
        if let Some(open) = pin.expanded {
            if r.width > 0. {
                world = world.child(selection(r, ink));
            }
            badge = badge.child(reveal(
                el().size(2. * radius, 2. * radius)
                    .key(format!("pin-avatar-{id}"))
                    .radius(radius)
                    .fill(fill)
                    .border(1., ink)
                    .center()
                    .child(label(initials, ty::TOOLBAR, ink)),
            ));
            let scale = open.scale;
            let (x, y) = (open.screen.origin.x as f32, open.screen.origin.y as f32);
            let right = (open.size.0 - x - EDGE) / scale;
            let left_space = (x - EDGE) / scale;
            let left = right < 286. && left_space > right;
            let width = right.max(left_space).clamp(112., 286.);
            let inner = width - 2. * INSET;
            let (_, body) = rune::text::measure(pin.text, &[], ty::BODY, Some(inner));
            const ACTION_HEIGHT: f32 = 26.;
            const BODY_GAP: f32 = spacing::COMPACT;
            let header = 2. * INSET + ACTION_HEIGHT + BODY_GAP;
            let below = (open.size.1 - y - EDGE) / scale;
            let top = (y - HEADER) / scale;
            let above = below < header + body.ceil() && top > below;
            let h = (header + body.ceil())
                .min(below.max(top))
                .max(header + ty::BODY.line_height);
            let dx = if left { radius - width } else { radius };
            let dy = if above { radius - h } else { radius };
            let background =
                crate::board::notch::corner(width, h, left, above, self.panel, self.line);
            let author = label(name, ty::TOOLBAR, self.fg)
                .key(format!("pin-author-{id}"))
                .min_w(0.)
                .grow(1.)
                .tip_if_cut::<S>(name, ty::TOOLBAR);
            let timestamp = label(&open.when, ty::METADATA, self.muted)
                .key(format!("pin-when-{id}"))
                .min_w(0.)
                .shrink()
                .tip_if_cut::<S>(&open.when, ty::METADATA);
            let card = col()
                .key(format!("pin-card-{id}"))
                .absolute(dx, dy)
                .size(width, h)
                .padding(INSET)
                .child(background)
                .hit()
                .child(
                    row()
                        .center_y()
                        .w_full()
                        .gap(spacing::COMPACT)
                        .h(ACTION_HEIGHT)
                        .pl(if !left && !above {
                            spacing::PIN_CLEARANCE
                        } else {
                            0.
                        })
                        .pr(if left && !above {
                            spacing::PIN_CLEARANCE
                        } else {
                            0.
                        })
                        .child(author)
                        .child(timestamp)
                        .child(self.review_actions::<S>(id, false, true)),
                )
                .child(
                    col()
                        .mt(BODY_GAP)
                        .w_full()
                        .h(h - header)
                        .scroll(ScrollSpec::default())
                        .child(
                            text(pin.text.to_owned())
                                .font(ty::BODY)
                                .color(self.fg)
                                .w_full()
                                .wrap(),
                        ),
                );
            badge = badge.child(reveal(card));
        } else {
            badge = badge.child(reveal(
                el().key(format!("pin-bubble-{id}"))
                    .size(32., 32.)
                    .center()
                    .child(Symbol::Bubble.draw(32., ink))
                    .child(
                        el().absolute(2., 2.)
                            .size(28., 28.)
                            .child(Symbol::Bubble.draw(28., fill)),
                    ),
            ));
        }
        Surface {
            world: world.child(badge),
            ..surface
        }
    }
}

#[cfg(test)]
mod editor_tests;
#[cfg(test)]
mod tests;
