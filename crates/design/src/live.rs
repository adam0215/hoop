//! Chrome and input capture for a live browser surface. Pointer coordinates
//! are in CSS pixels, independent of the canvas transform and preview scale.
use crate::spacing;
use crate::{
    Surface, accents,
    chrome::{BUTTON_SIZE, Chrome, Controls, Page, label},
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
        Self {
            world: self.world.child(pane),
            ..self
        }
    }
}

impl Chrome {
    pub(crate) fn follow_button<S: LiveControls>(&self, following: bool) -> rune::El {
        let accent = accents::linked(self.dark);
        let button = el()
            .key("follow-agent")
            .label("Follow agent")
            .role("switch")
            .checked(following)
            .focusable(true)
            .cursor(Cursor::Pointer)
            .size(BUTTON_SIZE, BUTTON_SIZE)
            .radius(corners::CONTROL)
            .center()
            .tip::<S>(
                if following {
                    "Stop following agent"
                } else {
                    "Follow agent"
                },
                Side::Bottom,
            )
            .on_press(|s: &mut S| s.follow())
            .child(Symbol::FollowAgent.draw(18., if following { accent } else { self.muted }));
        if following {
            button
                .fill(accent.alpha(0.13))
                .hover_fill(accent.alpha(0.2))
        } else {
            button.hover_fill(self.hover)
        }
    }

    pub fn activity<S: LiveControls>(
        &self,
        page: Page,
        size: (f32, f32),
        playing: bool,
        latest: bool,
    ) -> Page {
        if !playing && !latest {
            return page;
        }
        let side = BUTTON_SIZE + 2. * corners::CONTROL_INSET;
        let w = if playing { 148. } else { side };
        let (key, title) = if playing {
            ("stop-preview", "Stop preview (Esc)")
        } else {
            ("jump-to-latest", "Jump to latest change")
        };
        let button = row()
            .key(key)
            .label(title)
            .size(w - 2. * corners::CONTROL_INSET, BUTTON_SIZE)
            .center()
            .gap(spacing::ICON_LABEL)
            .role("button")
            .cursor(Cursor::Pointer)
            .focusable(true)
            .hover_fill(self.hover)
            .radius(corners::CONTROL)
            .tip::<S>(title, Side::Top);
        let button = if playing {
            button
                .child(Symbol::Close.draw(16., self.fg))
                .child(label("Stop preview", typography::TOOLBAR, self.fg))
                .on_press(|s: &mut S| s.stop())
        } else {
            button
                .child(Symbol::Locate.draw(17., self.fg))
                .on_press(|s: &mut S| s.jump())
        };
        let bar = el()
            .key("activity")
            .absolute(((size.0 - w) * 0.5).max(8.), size.1 - side - 18.)
            .size(w, side)
            .center()
            .fill(self.panel)
            .radius(corners::FLOATING)
            .border(1., self.line)
            .child(button);
        Page(page.0.child(bar))
    }
}
