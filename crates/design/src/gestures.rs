//! Native canvas input and frame chrome. Rune supplies precision and notch
//! flags directly from the OS, so wheel routing does not depend on speed.
use crate::spacing;
use crate::tooltip::Tooltip;
use crate::{
    Surface, Tile, accents,
    board::{Gesture, Navigation, PAD, SidebarControls},
    chrome::{Chrome, label},
    corners,
    icons::Symbol,
    typography,
};
use hoop_canvas::{ScreenPoint, ScreenRect};
use hoop_domain::{FrameId, Iteration};
use rune::{Cursor, El, WheelEvent, col, el, row};
pub use rune::{Drag, Phase};
mod controls;
pub use controls::{FrameAction, FrameControls, FrameMenu};
mod guides;
pub use guides::{AxisGuides, Measurement};

pub trait Interaction: Navigation + SidebarControls {
    fn canvas_drag(&mut self, event: &Drag, size: (f32, f32)) -> bool;
    fn frame_drag(&mut self, id: FrameId, header: bool, event: &Drag, size: (f32, f32)) -> bool;
    fn frame_action(&mut self, id: FrameId, action: FrameAction);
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
            tx.instant();
            if s.canvas_drag(d, size) {
                tx.live_only();
            }
        })
        .on_wheel(move |s: &mut S, e, tx| {
            tx.instant();
            if s.navigate(wheel(e), size) {
                tx.live_only();
            }
            true
        })
        .on_magnify(move |s: &mut S, e, tx| {
            tx.instant();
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
    pub iteration: Iteration,
    pub created: String,
    pub updated: String,
}

impl Surface<'_> {
    /// Each title drag target extends 48 logical points above the variant.
    /// Keep buttons as separate siblings so pressing one can't start a move.
    #[must_use]
    pub fn variant<S: Interaction>(
        mut self,
        tile: Tile<'_>,
        id: FrameId,
        c: Chrome,
        controls: FrameControls<'_>,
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
            .fill(self.tokens.frame)
            .radius(corners::FRAME)
            .clip_soft(corners::FRAME);
        let body = if controls.hidden {
            body
        } else {
            body.cursor(if space {
                Cursor::Grab
            } else {
                crate::feedback::cursor(c.dark, true)
            })
            .on_drag(move |s: &mut S, d, tx| {
                tx.instant();
                if s.frame_drag(id, false, d, size) {
                    tx.live_only();
                }
            })
        };
        let body = match tile.preview {
            Some(preview) => body.pixels(&preview.0),
            None => body,
        };
        let mut world = self.world.child(controls.entrance(body));
        if controls.hidden {
            return Self { world, ..self };
        }
        let edge = if tile.selected {
            self.tokens.selection
        } else {
            self.tokens.outline
        };
        let thickness = if tile.selected { 2. } else { 1. };
        world = world.child(
            controls.entrance(
                el().key(format!("{key}-outline"))
                    .absolute(x - thickness, y - thickness)
                    .size(w + 2. * thickness, h + 2. * thickness)
                    .radius(corners::FRAME + thickness)
                    .border(thickness, edge),
            ),
        );

        let layout = controls.layout(r, tile.selected);
        let title_color = if tile.selected { c.fg } else { c.muted };
        let mut name = row()
            .key(format!("{key}-title"))
            .absolute(x - spacing::STANDARD, y - 48.)
            .size(layout.title + spacing::STANDARD, 48.)
            .pl(spacing::STANDARD)
            .center_y()
            .label(format!("Move {}", tile.label))
            .cursor(Cursor::Grab)
            .on_drag(move |s: &mut S, d, tx| {
                tx.instant();
                if s.frame_drag(id, true, d, size) {
                    tx.live_only();
                }
            });
        if controls.working {
            name = name.gap(spacing::COMPACT).child(
                el().key(format!("{key}-working"))
                    .role("status")
                    .label("Agent working")
                    .size(7., 7.)
                    .radius(corners::CIRCLE)
                    .fill(accents::linked(c.dark))
                    .looping(rune::LoopSpec::opacity(1.6, 0., 0.5, 1.)),
            );
        }
        name = name.child(
            label(&tile.label, typography::TOOLBAR, title_color)
                .min_w(0.)
                .grow(1.),
        );
        world = world.child(name);
        if layout.actions {
            if let Some(menu) = controls.menu {
                self.menu = Some(Box::new(controls.popover::<S>(
                    id,
                    c,
                    &key,
                    &tile.label,
                    &layout,
                    menu,
                )));
            }
            world = controls.draw::<S>(world, id, c, &key, layout);
        }
        Self { world, ..self }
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
            .gap(spacing::ROOMY)
            .padding(spacing::INFO_INSET)
            .radius(corners::FLOATING)
            .fill(c.panel)
            .border(1., c.line)
            .on_background_press(|_: &mut S| ())
            .on_escape(move |s: &mut S, _| s.frame_action(id, FrameAction::Info))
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
                    .gap(spacing::COMPACT)
                    .child(label(title, typography::CAPTION, c.muted).grow(1.))
                    .child(label(&value, typography::CAPTION, c.fg).shrink().min_w(0.)),
            );
        }
        Self {
            world: self.world.child(info),
            ..self
        }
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
