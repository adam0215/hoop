//! Frame feedback uses a native cursor and shared, screen-space placement for drafts and pins.
use crate::{
    Surface, accents,
    board::SidebarControls,
    chrome::{Chrome, Page, label},
    corners,
    icons::Symbol,
    typography as ty,
};
use hoop_canvas::ScreenRect;
use hoop_domain::UserId;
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
    fn hover_pin(&mut self, id: u64, inside: bool);
}

const EDGE: f32 = 10.;
const INSET: f32 = 12.;

fn place(r: ScreenRect, (w, h): (f32, f32), (pw, ph): (f32, f32), gap: f32) -> (f32, f32) {
    let (x, y) = (r.origin.x as f32, r.origin.y as f32);
    let (right, bottom) = (x + r.width as f32 + gap, y + r.height as f32 + gap);
    let (left, top) = (x - gap - pw, y - gap - ph);
    let xmax = (w - pw - EDGE).max(EDGE);
    let ymin = if h - ph > 86. { 74. } else { EDGE };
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
            .min((size.1 - 2. * (EDGE + INSET)).max(1.));
        let h = height + 2. * INSET;
        let (x, y) = place(rect, size, (width, h), 10.);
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
