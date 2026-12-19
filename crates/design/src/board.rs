use crate::{
    Surface,
    chrome::{Action, Chrome, Controls, Page, label},
    icons::Symbol,
};
use hoop_canvas::{Camera, ScreenPoint};
use rune::{Cursor, Live, Phase, Pixels, PixelsWrap, ScrollSpec, col, el, row};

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

pub const PAD: f32 = 256.;
pub struct Motion {
    offset: Live<[f32; 2]>,
    scale: Live<f32>,
    dots: [Pixels; 2],
}

fn dot(color: u8) -> Pixels {
    // One transparent cell, repeated by the renderer. The edges are empty.
    let mut rgba = vec![0; 48 * 48 * 4];
    for y in 22..26 {
        for x in 22..26 {
            let i = (48 * y + x) * 4;
            let r = (x as f32 - 23.5).hypot(y as f32 - 23.5);
            rgba[i..i + 4].copy_from_slice(&[
                color,
                color,
                color,
                ((2.1 - r).clamp(0., 1.) * 39.) as u8,
            ]);
        }
    }
    Pixels::from_rgba(48, 48, rgba)
}

impl Default for Motion {
    fn default() -> Self {
        Self {
            offset: Live::new([0.; 2]),
            scale: Live::new(1.),
            dots: [dot(40), dot(245)],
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
    pub camera: Camera,
    pub motion: &'a Motion,
    pub sidebar: bool,
}

impl Chrome {
    pub fn board<'a, S: Navigation>(
        &self,
        b: Board<'_>,
        surface: Surface<'_>,
        comments: impl Iterator<Item = (u64, &'a str)>,
    ) -> Page {
        let (w, h) = b.size;
        let camera = b.camera.pan(PAD.into(), PAD.into());
        let mut step = 24. * camera.scale().clamp(0.0625, 16.);
        while step < 16. {
            step *= 2.;
        }
        while step > 32. {
            step *= 0.5;
        }
        let phase = |coord: f64| (-coord * camera.scale()).rem_euclid(step) as f32;
        let grid = [
            phase(camera.origin().x),
            phase(camera.origin().y),
            step as f32,
            step as f32,
        ];
        let stage = el()
            .absolute(-PAD, -PAD)
            .size(w + 2. * PAD, h + 2. * PAD)
            .key("world")
            .origin(0., 0.)
            .live_scale(&b.motion.scale)
            .live_offset(&b.motion.offset)
            .pixels_wrap(
                &b.motion.dots[usize::from(self.dark)],
                grid,
                PixelsWrap::Repeat,
            )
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
            for (frame, body) in comments {
                any = true;
                list = list.child(
                    col()
                        .gap(6.)
                        .child(label(&format!("Frame {}", frame + 1), 13., self.muted))
                        .child(
                            rune::text(body.to_owned())
                                .wrap()
                                .color(self.fg)
                                .font(super::chrome::font(16.)),
                        ),
                );
            }
            if !any {
                list = list.child(label("No comments yet", 15., self.muted));
            }
            let panel = col()
                .key("comments-panel")
                .focus_return("comments")
                .on_escape(|s: &mut S, _| s.act(Action::Comments))
                .absolute(right - rail, 16.)
                .size(rail, h - 32.)
                .padding(18.)
                .gap(24.)
                .radius(15.)
                .fill(self.panel)
                .border(1., self.line)
                .child(
                    row()
                        .center_y()
                        .child(label("Comments", 23., self.fg).grow(1.))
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
                el().absolute(right - 44., 16.)
                    .size(44., 44.)
                    .center()
                    .radius(12.)
                    .fill(self.panel)
                    .border(1., self.line)
                    .child(self.button::<S>(
                        "comments",
                        "Comments",
                        Symbol::Comments,
                        Action::Comments,
                    )),
            );
            right -= 54.;
        }
        let width = (right - 16.).min(324.);
        let dock = row()
            .absolute(16., 16.)
            .w((right - 16.).max(44.))
            .justify_end();
        let bar = row()
            .h(44.)
            .center_y()
            .gap(4.)
            .radius(12.)
            .fill(self.panel)
            .border(1., self.line)
            .px(4.)
            .child(self.button::<S>("back", "Back to projects", Symbol::Back, Action::Back));
        if width > 100. {
            root = root.child(
                dock.child(
                    bar.max_w(width)
                        .child(label(b.name, 16., self.fg).shrink().min_w(0.))
                        .child(el().w(8.)),
                ),
            );
        } else {
            root = root.child(dock.child(bar));
        }
        Page(root)
    }
}
