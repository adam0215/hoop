//! Chrome and input capture for a live browser surface. Pointer coordinates
//! are in CSS pixels, independent of the canvas transform and preview scale.
use crate::{
    Surface, accents,
    chrome::{Chrome, Controls, Page, label},
    corners,
    icons::Symbol,
    tooltip::Tooltip,
    typography,
};
use hoop_canvas::ScreenRect;
use hoop_domain::FrameId;
use rune::{Cursor, Phase, Side, el, row};

#[derive(Debug, Clone)]
pub enum Input {
    Pointer(&'static str, f32, f32),
    Scroll(f32, f32, f32, f32),
    Text(String),
    Key(&'static str),
}
pub trait LiveControls: Controls {
    fn web_input(&mut self, input: Input);
    fn follow(&mut self);
    fn jump(&mut self);
    fn stop(&mut self);
}

impl Surface<'_> {
    #[must_use]
    pub fn browser<S: LiveControls>(
        self,
        id: FrameId,
        rect: ScreenRect,
        pixels: (u32, u32),
    ) -> Self {
        let (w, h) = (rect.width as f32, rect.height as f32);
        let (sx, sy) = (pixels.0 as f32 / w, pixels.1 as f32 / h);
        let pane = el()
            .key(format!("web-{}-{}", id.project.0, id.number))
            .absolute(rect.origin.x as f32, rect.origin.y as f32)
            .size(w, h)
            .label("Interactive preview")
            .cursor(Cursor::Default)
            .on_drag(move |s: &mut S, d, tx| {
                let kind = match d.phase {
                    Phase::Down => "down",
                    Phase::Move => "hover",
                    Phase::Up => "up",
                };
                s.web_input(Input::Pointer(kind, d.x * sx, d.y * sy));
                tx.request_poll();
            })
            .on_pointer_move_local(move |s: &mut S, p, tx| {
                if !p.pressing {
                    s.web_input(Input::Pointer("hover", p.x * sx, p.y * sy));
                    tx.request_poll();
                }
            })
            .on_wheel(move |s: &mut S, e, tx| {
                if e.mods.cmd || e.mods.ctrl {
                    return false;
                }
                s.web_input(Input::Scroll(e.x * sx, e.y * sy, -e.dx, -e.dy));
                tx.request_poll();
                true
            });
        Self(self.0.child(pane), self.1)
    }
}

impl Chrome {
    pub fn activity<S: LiveControls>(
        &self,
        page: Page,
        size: (f32, f32),
        follow: bool,
        working: bool,
        playing: bool,
        latest: bool,
    ) -> Page {
        let w = if playing { 148. } else { 184. };
        let bar = row()
            .key("activity")
            .absolute(((size.0 - w) * 0.5).max(8.), size.1 - 62.)
            .size(w, 44.)
            .px(corners::CONTROL_INSET)
            .gap(4.)
            .center_y()
            .fill(self.panel)
            .radius(corners::FLOATING)
            .border(1., self.line);
        let button = |key: &str, title: &str| {
            row()
                .key(key.to_string())
                .label(title.to_string())
                .h(36.)
                .center()
                .gap(7.)
                .role("button")
                .cursor(Cursor::Pointer)
                .focusable(true)
                .hover_fill(self.hover)
                .radius(corners::CONTROL)
                .tip::<S>(title, Side::Top)
        };
        let bar = if playing {
            bar.child(
                button("stop-preview", "Stop preview (Esc)")
                    .grow(1.)
                    .child(Symbol::Close.draw(16., self.fg))
                    .child(label("Stop preview", typography::TOOLBAR, self.fg))
                    .on_press(|s: &mut S| s.stop()),
            )
        } else {
            let dot = if working || follow {
                accents::linked(self.dark)
            } else {
                self.muted
            };
            let title = if follow {
                "Following agent"
            } else {
                "Follow agent"
            };
            let jump = button("jump-to-latest", "Jump to latest change")
                .w(36.)
                .child(Symbol::Locate.draw(17., if latest { self.fg } else { self.muted }));
            bar.child(
                button(
                    "follow-agent",
                    if follow {
                        "Stop following"
                    } else {
                        "Follow agent"
                    },
                )
                .grow(1.)
                .child(el().size(7., 7.).radius(corners::CIRCLE).fill(dot))
                .child(label(title, typography::TOOLBAR, self.fg))
                .on_press(|s: &mut S| s.follow()),
            )
            .child(el().size(1., 16.).fill(self.line))
            .child(if latest {
                jump.on_press(|s: &mut S| s.jump())
            } else {
                jump.disabled(true)
            })
        };
        Page(page.0.child(bar))
    }
}
