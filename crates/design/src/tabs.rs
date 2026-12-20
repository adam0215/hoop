//! Compact window chrome. Only build overflow rows while the menu is open.
use crate::spacing;
use crate::tooltip::Tooltip;
use crate::{
    chrome::{Chrome, Page, label},
    corners,
    icons::Symbol,
    typography,
};
use hoop_domain::TabId;
use rune::{Cursor, ScrollSpec, col, el, row};

pub const HEIGHT: f32 = 36.;

const PITCH: f32 = 144.;
const BUTTON: f32 = 28.;
const GAP: f32 = 4.;
const HOME: f32 = BUTTON + GAP;
const LABEL_INSET: f32 = 10.;

pub struct Layout {
    count: usize,
    start: f32,
    pitch: f32,
    more: f32,
}

impl Layout {
    pub fn capacity(&self) -> usize {
        if self.more == 0. {
            usize::MAX
        } else {
            self.count
        }
    }

    pub fn new(width: f32, total: usize, insets: rune::ChromeInsets) -> Self {
        let start = if insets.leading > 0. {
            insets.leading + 16.
        } else {
            crate::board::BACK_CENTER - BUTTON / 2.
        };
        let end = if insets.trailing > 0. {
            insets.trailing + 8.
        } else {
            6.
        };
        // Each pitch already includes the gap before the next button.
        let room = (width - start - HOME - end - BUTTON).max(1.);
        let more = if total as f32 * PITCH <= room {
            0.
        } else if total < 100 {
            36.
        } else {
            60.
        };
        let space = (room - more).max(1.);
        let count = ((space / PITCH) as usize).max(1).min(total);
        Self {
            start,
            count,
            pitch: space.min(PITCH),
            more,
        }
    }
}

pub enum Action {
    Home,
    Add,
    Select(TabId),
    Close(TabId),
    Hover(TabId, bool),
    Overflow,
    Move(TabId, usize),
}
pub trait Controls: crate::chrome::Controls {
    fn tab_action(&mut self, action: Action);
}

pub struct Item<'a> {
    pub id: TabId,
    pub name: &'a str,
    pub active: bool,
    pub hovered: bool,
}

impl Chrome {
    pub fn tabs<'a, S: Controls>(
        &self,
        page: Page,
        size: (f32, f32),
        layout: Layout,
        open: bool,
        home: bool,
        mut items: impl ExactSizeIterator<Item = Item<'a>>,
    ) -> Page {
        let start = layout.start + HOME;
        let mut bar = row()
            .absolute(layout.start, 0.)
            .h(HEIGHT)
            .center_y()
            .gap(GAP)
            .child(
                el().key("projects-home")
                    .label("Projects")
                    .tip::<S>("Projects", rune::Side::Bottom)
                    .role("button")
                    .focusable(true)
                    .cursor(Cursor::Pointer)
                    .size(BUTTON, BUTTON)
                    .center()
                    .radius(corners::CONTROL)
                    .fill(if home { self.hover } else { self.bg })
                    .hover_fill(self.hover)
                    .child(Symbol::Projects.draw(16., if home { self.fg } else { self.muted }))
                    .on_press(|s: &mut S| s.tab_action(Action::Home)),
            );
        let Layout {
            count, pitch, more, ..
        } = layout;
        for Item {
            id,
            name,
            active,
            hovered,
        } in items.by_ref().take(count)
        {
            let title = el()
                .key(format!("tab-{id}"))
                .role("tab")
                .a11y_selected(active)
                .label(name.to_owned())
                .tip::<S>(name.to_owned(), rune::Side::Bottom)
                .focusable(true)
                .cursor(Cursor::Pointer)
                .grow(1.)
                .min_w(0.)
                .h(BUTTON)
                .center_y()
                .pl(LABEL_INSET)
                .pr(if hovered { 0. } else { LABEL_INSET })
                .child(
                    label(
                        name,
                        typography::TOOLBAR,
                        if active { self.fg } else { self.muted },
                    )
                    .w_full(),
                )
                .on_press(move |s: &mut S| s.tab_action(Action::Select(id)))
                .on_drag(move |s: &mut S, d, _| {
                    if !d.cancelled() && d.dx.abs() >= 4. {
                        let to = (((d.window[0] - start) / pitch) as usize).min(count - 1);
                        s.tab_action(Action::Move(id, to));
                    }
                });
            let mut slot = row()
                .key(format!("slot-{id}"))
                .size((pitch - GAP).max(1.), BUTTON)
                .pr(if hovered { 4. } else { 0. })
                .center_y()
                .radius(corners::CONTROL)
                .on_hover_change(move |s: &mut S, inside, _| {
                    s.tab_action(Action::Hover(id, inside))
                })
                .child(title);
            if hovered {
                let close = el()
                    .key(format!("close-tab-{id}"))
                    .role("button")
                    .label("Close tab")
                    .cursor(Cursor::Pointer)
                    .size(20., 20.)
                    .center()
                    .radius(corners::FRAME)
                    .hover_fill(self.line)
                    .child(Symbol::Close.draw(14., self.fg))
                    .on_press(move |s: &mut S| s.tab_action(Action::Close(id)));
                slot = slot.child(close);
            }
            if active {
                slot = slot.fill(self.panel).border(1., self.line)
            } else {
                slot = slot.hover_fill(self.hover)
            }
            bar = bar.child(slot);
        }
        let hidden = items.len();
        if hidden > 0 {
            let text = format!("+{hidden}");
            bar = bar.child(
                el().key("tab-overflow")
                    .role("button")
                    .focusable(true)
                    .label(format!("{hidden} more tabs"))
                    .size(more - GAP, BUTTON)
                    .center()
                    .hover_fill(self.hover)
                    .radius(corners::CONTROL)
                    .cursor(Cursor::Pointer)
                    .child(label(&text, typography::CAPTION, self.muted))
                    .on_press(|s: &mut S| s.tab_action(Action::Overflow)),
            );
        }
        bar = bar.child(
            el().key("add-tab")
                .role("button")
                .label("New tab")
                .tip::<S>("New tab", rune::Side::Bottom)
                .focusable(true)
                .size(BUTTON, BUTTON)
                .center()
                .hover_fill(self.hover)
                .radius(corners::CONTROL)
                .cursor(Cursor::Pointer)
                .child(Symbol::Create.draw(16., self.muted))
                .on_press(|s: &mut S| s.tab_action(Action::Add)),
        );
        let mut root = page.0.child(
            el().key("tab-bar")
                .absolute(0., 0.)
                .size(size.0, HEIGHT)
                .fill(self.bg)
                .window_drag()
                .hit()
                .child(bar),
        );
        if open && hidden > 0 {
            let width = (size.0 - 12.).clamp(1., 264.);
            let left = (start + count as f32 * pitch + more - width).max(6.);
            let mut list = col()
                .key("hidden-tabs")
                .w_full()
                .h((hidden as f32 * 34.).min((size.1 - HEIGHT - 24.).max(34.)))
                .scroll(ScrollSpec::default());
            for Item { id, name, .. } in items {
                list = list.child(
                    row()
                        .key(format!("hidden-tab-{id}"))
                        .role("button")
                        .label(name.to_owned())
                        .focusable(true)
                        .cursor(Cursor::Pointer)
                        .w_full()
                        .h(34.)
                        .center_y()
                        .px(spacing::ROOMY)
                        .hover_fill(self.hover)
                        .radius(corners::MENU_ITEM)
                        .child(label(name, typography::MENU, self.fg).grow(1.))
                        .on_hover_change(move |s: &mut S, inside, _| {
                            s.tab_action(Action::Hover(id, inside))
                        })
                        .on_press(move |s: &mut S| s.tab_action(Action::Select(id))),
                );
            }
            root = root
                .on_escape(|s: &mut S, _| s.tab_action(Action::Overflow))
                .child(
                    el().key("dismiss-tabs")
                        .absolute(0., 0.)
                        .size(size.0, size.1)
                        .on_press(|s: &mut S| s.tab_action(Action::Overflow)),
                )
                .child(
                    col()
                        .key("tab-menu")
                        .absolute(left, HEIGHT)
                        .w(width)
                        .padding(corners::MENU_INSET)
                        .radius(corners::FLOATING)
                        .fill(self.panel)
                        .child(list),
                );
        }
        Page(root)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reserve_sixteen_points_after_left_controls_and_eight_before_right_controls() {
        let left = Layout::new(900., 2, rune::ChromeInsets::new(76., 0., HEIGHT));
        assert_eq!(left.start, 76. + 16.);
        let width = 24. + HOME + 2. * PITCH + BUTTON + 8. + 138.;
        let right = rune::ChromeInsets::new(0., 138., HEIGHT);
        let full = Layout::new(width, 2, right);
        assert_eq!(full.start, 24.);
        assert_eq!(
            width - 138. - (full.start + HOME + full.pitch * full.count as f32 + BUTTON),
            8.
        );
        assert_eq!(Layout::new(width - 1., 2, right).count, 1);
    }
}
