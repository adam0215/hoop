//! Native canvas input and frame chrome. Rune supplies precision and notch
//! flags directly from the OS, so wheel routing does not depend on speed.
use crate::{
    Surface, Tile, accents,
    board::{Gesture, Navigation, PAD, SidebarControls},
    chrome::{Chrome, label},
    corners,
    icons::Symbol,
    typography,
};
use hoop_canvas::{ScreenPoint, ScreenRect};
use hoop_domain::FrameId;
use rune::{Cursor, El, WheelEvent, col, el, row};
pub use rune::{Drag, Phase};

pub trait Interaction: Navigation + SidebarControls {
    fn background(&mut self);
    fn frame_drag(&mut self, id: FrameId, header: bool, event: &Drag, size: (f32, f32)) -> bool;
    fn toggle_info(&mut self, id: FrameId);
    fn toggle_favorite(&mut self, id: FrameId);
}

fn wheel(e: WheelEvent) -> Gesture {
    if e.mods.cmd || e.mods.ctrl || (!e.precise && !e.touch && e.dy != 0.) {
        let factor = e.ticks.filter(|t| *t != 0.).map_or_else(
            || (f64::from(e.dy) * 0.004).exp(),
            |t| 1.15_f64.powf(f64::from(t)),
        );
        Gesture::Zoom(
            ScreenPoint {
                x: e.x.into(),
                y: e.y.into(),
            },
            factor,
        )
    } else {
        Gesture::Pan(e.dx.into(), e.dy.into())
    }
}

pub(crate) fn field<S: Interaction>(size: (f32, f32), dark: bool, space: bool, stage: El) -> El {
    let (w, h) = size;
    el().key("canvas")
        .absolute(0., 0.)
        .size(w, h)
        .cursor(if space {
            Cursor::Grab
        } else {
            crate::feedback::cursor(dark, false)
        })
        .on_drag(move |s: &mut S, d, tx| {
            if matches!(d.phase, Phase::Down) {
                s.background();
                s.navigate(Gesture::Start, size);
            } else if s.navigate(Gesture::Drag(d.dx.into(), d.dy.into()), size) {
                tx.live_only();
            }
        })
        .on_wheel(move |s: &mut S, e, tx| {
            if s.navigate(wheel(e), size) {
                tx.live_only();
            }
            true
        })
        .on_magnify(move |s: &mut S, e, tx| {
            let focus = ScreenPoint {
                x: e.x.into(),
                y: e.y.into(),
            };
            if s.navigate(Gesture::Zoom(focus, 1. + f64::from(e.delta)), size) {
                tx.live_only();
            }
            true
        })
        .child(stage)
}

pub struct Details<'a> {
    pub name: &'a str,
    pub resolution: String,
    pub iteration: u64,
    pub created: String,
    pub updated: String,
}

impl Surface<'_> {
    /// Each title drag target extends 48 logical points above the variant.
    /// Keep buttons as separate siblings so pressing one can't start a move.
    #[must_use]
    pub fn variant<S: Interaction>(
        self,
        tile: Tile<'_>,
        id: FrameId,
        c: Chrome,
        favorite: bool,
        space: bool,
        size: (f32, f32),
    ) -> Self {
        let r = tile.rect;
        let (x, y, w, h) = (
            r.origin.x as f32,
            r.origin.y as f32,
            r.width as f32,
            r.height as f32,
        );
        if ![x, y, w, h].iter().all(|n| n.is_finite()) || w <= 0. || h <= 0. {
            return self;
        }
        let key = tile.key;
        let body = el()
            .key(key.clone())
            .absolute(x, y)
            .size(w, h)
            .label(tile.label.clone())
            .fill(self.1.frame)
            .radius(corners::FRAME)
            .clip_soft(corners::FRAME)
            .cursor(if space {
                Cursor::Grab
            } else {
                crate::feedback::cursor(c.dark, true)
            })
            .on_drag(move |s: &mut S, d, tx| {
                if s.frame_drag(id, false, d, size) {
                    tx.live_only();
                }
            });
        let body = match tile.preview {
            Some(preview) => body.pixels(&preview.0),
            None => body,
        };
        let mut world = self.0.child(body);
        let edge = if tile.selected {
            self.1.selection
        } else {
            self.1.outline
        };
        let thickness = if tile.selected { 2. } else { 1. };
        world = world.child(
            el().absolute(x - thickness, y - thickness)
                .size(w + 2. * thickness, h + 2. * thickness)
                .radius(corners::FRAME + thickness)
                .border(thickness, edge),
        );

        let title_color = if tile.selected { c.fg } else { c.muted };
        let name = el()
            .key(format!("{key}-title"))
            .absolute(x - 8., y - 48.)
            .size((w - 48.).max(48.), 48.)
            .pl(8.)
            .center_y()
            .label(format!("Move {}", tile.label))
            .cursor(Cursor::Grab)
            .on_drag(move |s: &mut S, d, tx| {
                if s.frame_drag(id, true, d, size) {
                    tx.live_only();
                }
            })
            .child(label(&tile.label, typography::TOOLBAR, title_color).w_full());
        world = world.child(name);
        if w >= 96. {
            let control = |offset: f32, suffix: &str, title: &str| {
                el().key(format!("{key}-{suffix}"))
                    .absolute(x + w - offset, y - 38.)
                    .role("button")
                    .label(title.to_owned())
                    .help(title)
                    .focusable(true)
                    .cursor(Cursor::Pointer)
                    .size(28., 28.)
                    .center()
                    .radius(corners::CONTROL)
                    .hover_fill(c.hover)
            };
            let info = control(56., "info", "Frame details")
                .child(Symbol::Info.draw(16., c.muted))
                .on_press(move |s: &mut S| s.toggle_info(id));
            let (action, icon, color) = if favorite {
                (
                    "Remove favorite",
                    Symbol::FavoriteFilled,
                    accents::favorite(c.dark),
                )
            } else {
                ("Favorite", Symbol::Favorite, c.muted)
            };
            let heart = control(28., "favorite", action)
                .child(icon.draw(16., color))
                .on_press(move |s: &mut S| s.toggle_favorite(id));
            world = world.child(info).child(heart);
        }
        Self(world, self.1)
    }

    #[must_use]
    pub fn guides(self, c: Chrome, (x, y): (Option<f32>, Option<f32>), size: (f32, f32)) -> Self {
        let mut world = self.0;
        let color = accents::alignment(c.dark);
        if let Some(x) = x {
            world = world.child(el().absolute(x, 0.).size(1., size.1 + 2. * PAD).fill(color));
        }
        if let Some(y) = y {
            world = world.child(el().absolute(0., y).size(size.0 + 2. * PAD, 1.).fill(color));
        }
        Self(world, self.1)
    }

    #[must_use]
    pub fn details<S: Interaction>(
        self,
        id: FrameId,
        c: Chrome,
        r: ScreenRect,
        bounds: (f32, f32),
        data: Details<'_>,
    ) -> Self {
        let width = (bounds.0 - 32.).clamp(100., 252.);
        let x = ((r.origin.x + r.width) as f32 - width)
            .clamp(PAD + 16., PAD + (bounds.0 - width - 16.).max(16.));
        let y = (r.origin.y as f32 + 4.)
            .min(PAD + bounds.1 - 172.)
            .max(PAD + 16.);
        let mut info = col()
            .key("frame-details")
            .absolute(x, y)
            .w(width)
            .gap(10.)
            .padding(14.)
            .radius(corners::FLOATING)
            .fill(c.panel)
            .border(1., c.line)
            .on_background_press(|_: &mut S| ())
            .on_escape(move |s: &mut S, _| s.toggle_info(id))
            .child(label(data.name, typography::BODY, c.fg).w_full());
        for (title, value) in [
            ("Resolution", data.resolution),
            ("Created", data.created),
            ("Updated", data.updated),
            ("Iteration", data.iteration.to_string()),
        ] {
            info = info.child(
                row()
                    .w_full()
                    .gap(6.)
                    .child(label(title, typography::CAPTION, c.muted).grow(1.))
                    .child(label(&value, typography::CAPTION, c.fg).shrink().min_w(0.)),
            );
        }
        Self(self.0.child(info), self.1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn trackpad_pans_and_wheel_zooms_at_pointer() {
        let e = WheelEvent::new(0., 32.).at(123., 321.);
        assert!(matches!(wheel(e.precise(true)), Gesture::Pan(0., 32.)));
        assert!(
            matches!(wheel(e),Gesture::Zoom(p,factor) if factor>1. && p==ScreenPoint{x:123.,y:321.})
        );
    }
}
