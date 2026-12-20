use super::*;
use rune::{Align, Beat, Easing, HasPopup, Sequence, Side};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FrameMenu {
    Actions,
    ConfirmDelete,
}

#[derive(Clone, Copy)]
pub enum FrameAction {
    Menu(Option<FrameMenu>),
    Width(u32),
    Info,
    Favorite,
    History,
    TogglePlay,
    Delete,
}

#[derive(Default)]
pub struct FrameControls<'a> {
    pub favorite: bool,
    pub playing: bool,
    pub hidden: bool,
    pub fresh: bool,
    pub working: bool,
    pub breakpoints: &'a [u32],
    /// Logical width before applying the camera transform.
    pub width: f64,
    pub menu: Option<FrameMenu>,
}

const BUTTON: f32 = 28.;
const PITCH: f32 = 40.;
const GAP: f32 = 4.;

pub(super) struct Layout {
    pub title: f32,
    pub actions: bool,
    full: bool,
    widths: bool,
    right: f32,
    top: f32,
}

impl FrameControls<'_> {
    pub(super) fn entrance(&self, node: El) -> El {
        // Polls mount elements without an input transition. A one-shot sequence
        // runs on Rune's presentation clock and lands immediately for Reduce Motion.
        const ARRIVE: &[Beat] = &[
            Beat::new(0.).translate(0., 4.).opacity(0.35),
            Beat::new(0.2).easing(Easing::EASE_OUT),
        ];
        if self.fresh {
            node.transition(rune::Transition::none())
                .sequence(Sequence::new(ARRIVE))
        } else {
            node
        }
    }

    pub(super) fn layout(&self, rect: ScreenRect, selected: bool) -> Layout {
        // At overview zoom, expand only the selected title enough to reach
        // the menu, including after switching to a very small breakpoint.
        let mut w = rect.width as f32;
        if selected || self.menu.is_some() {
            w = w.max(2. * BUTTON);
        }
        // Reserve a drag target first. Keep the whole width selector together
        // so the active choice is never stranded outside the visible group.
        let actions = w >= 2. * BUTTON;
        let full = w >= 3. * BUTTON + 40.;
        let buttons = if full {
            3. * BUTTON
        } else if actions {
            BUTTON
        } else {
            0.
        };
        let strip = self.breakpoints.len().min(3) as f32 * PITCH + GAP;
        let widths = !self.breakpoints.is_empty() && w - buttons - strip >= 48.;
        Layout {
            title: w - buttons - if widths { strip } else { 0. },
            actions,
            full,
            widths,
            right: rect.origin.x as f32 + w,
            top: rect.origin.y as f32 - 38.,
        }
    }

    fn favorite_icon(&self) -> Symbol {
        if self.favorite {
            Symbol::FavoriteFilled
        } else {
            Symbol::Favorite
        }
    }

    pub(super) fn draw<S: Interaction>(
        &self,
        mut world: El,
        id: FrameId,
        c: Chrome,
        key: &str,
        name: &str,
        layout: Layout,
    ) -> El {
        let button = |suffix: &str, title: &str, action: FrameAction| {
            el().key(format!("{key}-{suffix}"))
                .role("button")
                .label(title.to_owned())
                .focusable(true)
                .cursor(Cursor::Pointer)
                .center()
                .radius(corners::CONTROL)
                .hover_fill(c.hover)
                .on_press(move |s: &mut S| s.frame_action(id, action))
        };
        let icon = |offset: f32, suffix: &str, title: &str, action| {
            button(suffix, title, action)
                .absolute(layout.right - offset, layout.top)
                .size(BUTTON, BUTTON)
        };
        let offset = if layout.full { 3. * BUTTON } else { BUTTON };
        if layout.widths {
            let start = layout.right - offset - GAP - self.breakpoints.len().min(3) as f32 * PITCH;
            for (i, &width) in self.breakpoints.iter().take(3).enumerate() {
                let active = self.width == f64::from(width);
                let mut choice = button(
                    &format!("width-{width}"),
                    &format!("Set frame width to {width} pixels"),
                    FrameAction::Width(width),
                )
                .absolute(start + i as f32 * PITCH, layout.top + 2.)
                .size(PITCH - 2., BUTTON - 4.)
                .checked(active);
                if active {
                    choice = choice.fill(c.line).hover_fill(c.line);
                }
                world = world.child(choice.child(label(
                    &width.to_string(),
                    typography::METADATA,
                    if active { c.fg } else { c.muted },
                )));
            }
        }
        let more = icon(
            offset,
            "more",
            "Frame actions",
            FrameAction::Menu(Some(FrameMenu::Actions)),
        )
        .has_popup(HasPopup::Menu)
        .expanded(self.menu.is_some())
        .tip::<S>("Frame actions", Side::Bottom)
        .child(Symbol::FrameActions.draw(16., if self.menu.is_some() { c.fg } else { c.muted }));
        world = world.child(more);
        if layout.full {
            let info = icon(2. * BUTTON, "info", "Frame details", FrameAction::Info)
                .tip::<S>("Frame details", Side::Bottom)
                .child(Symbol::Info.draw(16., c.muted));
            let heart = icon(
                BUTTON,
                "favorite",
                crate::tooltip::favorite_label(self.favorite),
                FrameAction::Favorite,
            )
            .live_tip::<S>(crate::tooltip::Subject::Favorite(id), Side::Bottom)
            .child(self.favorite_icon().draw(
                16.,
                if self.favorite {
                    accents::favorite(c.dark)
                } else {
                    c.muted
                },
            ));
            world = world.child(info).child(heart);
        }
        if let Some(menu) = self.menu {
            world = world.child(self.popover::<S>(id, c, key, name, layout, menu));
        }
        world
    }

    fn popover<S: Interaction>(
        &self,
        id: FrameId,
        c: Chrome,
        key: &str,
        name: &str,
        layout: Layout,
        menu: FrameMenu,
    ) -> El {
        let trigger = format!("{key}-more");
        let confirm = menu == FrameMenu::ConfirmDelete;
        let mut panel = col()
            .key(if confirm {
                "frame-confirm"
            } else {
                "frame-menu"
            })
            .modal(true, move |s: &mut S| {
                s.frame_action(id, FrameAction::Menu(None))
            })
            .focus_return(trigger.clone())
            .anchored_fit(trigger, Side::Bottom, Align::End, 6.)
            .anchored_unscaled()
            .anchored_margin(12.)
            .scroll(rune::ScrollSpec::default())
            .w(if confirm { 224. } else { 184. })
            .padding(corners::MENU_INSET)
            .radius(corners::FLOATING)
            .border(1., c.line)
            .fill(c.panel)
            .shadow(
                4.,
                16.,
                rune::Color::BLACK.alpha(if c.dark { 0.28 } else { 0.1 }),
            );
        let item = |suffix: &str, title: &str, symbol: Option<Symbol>, action: FrameAction| {
            let danger = matches!(
                action,
                FrameAction::Delete | FrameAction::Menu(Some(FrameMenu::ConfirmDelete))
            );
            let color = if danger {
                accents::destructive(c.dark)
            } else {
                c.fg
            };
            let mut item = row()
                .key(format!("{key}-{suffix}"))
                .role(if confirm { "button" } else { "menuitem" })
                .label(title.to_owned())
                .focusable(true)
                .cursor(Cursor::Pointer)
                .w_full()
                .h(32.)
                .px(10.)
                .gap(9.)
                .center_y()
                .radius(corners::MENU_ITEM)
                .hover_fill(c.hover)
                .on_press(move |s: &mut S| s.frame_action(id, action));
            if let Some(symbol) = symbol {
                item = item.child(symbol.draw(16., color));
            } else {
                item = item.child(el().w(16.));
            }
            item.child(label(title, typography::MENU, color))
        };
        if confirm {
            return panel
                .role("alertdialog")
                .label(format!("Delete {name} and its comments and history?"))
                .child(
                    label("Delete frame?", typography::BODY, c.fg)
                        .px(10.)
                        .mt(8.),
                )
                .child(
                    label(name, typography::TOOLBAR, c.fg)
                        .w_full()
                        .px(10.)
                        .mt(4.),
                )
                .child(
                    rune::text("Its comments and history will also be deleted.")
                        .font(typography::CAPTION)
                        .color(c.muted)
                        .wrap()
                        .w_full()
                        .px(10.)
                        .mt(4.)
                        .mb(8.),
                )
                .child(
                    item(
                        "cancel",
                        "Cancel",
                        Some(Symbol::Close),
                        FrameAction::Menu(None),
                    )
                    .autofocus(),
                )
                .child(item(
                    "confirm-delete",
                    "Delete frame",
                    Some(Symbol::Delete),
                    FrameAction::Delete,
                ));
        }
        let (play, symbol) = if self.playing {
            ("Stop", Symbol::Stop)
        } else {
            ("Play", Symbol::Play)
        };
        panel = panel
            .role("menu")
            .label(format!("Actions for {name}"))
            .focus_group()
            .child(item("play", play, Some(symbol), FrameAction::TogglePlay))
            .child(item(
                "history",
                "History",
                Some(Symbol::History),
                FrameAction::History,
            ));
        if !layout.full {
            panel = panel
                .child(item(
                    "info",
                    "Frame details",
                    Some(Symbol::Info),
                    FrameAction::Info,
                ))
                .child(item(
                    "favorite",
                    crate::tooltip::favorite_label(self.favorite),
                    Some(self.favorite_icon()),
                    FrameAction::Favorite,
                ));
        }
        if !layout.widths {
            for &width in self.breakpoints.iter().take(3) {
                let active = self.width == f64::from(width);
                panel = panel.child(
                    item(
                        &format!("width-{width}"),
                        &format!("Width {width} px"),
                        active.then_some(Symbol::Selected),
                        FrameAction::Width(width),
                    )
                    .role("menuitemradio")
                    .checked(active),
                );
            }
        }
        panel
            .child(el().w_full().h(1.).my(4.).fill(c.line))
            .child(item(
                "delete",
                "Delete frame…",
                Some(Symbol::Delete),
                FrameAction::Menu(Some(FrameMenu::ConfirmDelete)),
            ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Runtime};

    #[test]
    fn fresh_artwork_arrives_on_a_background_update_and_settles() {
        let mut rt = Runtime::new(
            false,
            |created, _| {
                let root = el().w_full().h_full();
                if !*created {
                    return root;
                }
                let controls = FrameControls {
                    fresh: true,
                    ..Default::default()
                };
                root.child(controls.entrance(el().key("art").size(90., 60.)))
            },
            (200., 100.),
            Env::default(),
        );
        rt.frame(0.);
        rt.poll = Some(|created, _, _| !std::mem::replace(created, true));
        rt.frame(0.);
        rt.frame(0.08);
        let opacity = |rt: &Runtime<bool>| {
            rt.elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some("art"))
                .map(|e| e.opacity)
        };
        let mid = opacity(&rt);
        assert!(
            mid.is_some_and(|alpha| (0.3..1.).contains(&alpha)),
            "{mid:?}"
        );
        for _ in 0..15 {
            rt.frame(0.016);
        }
        assert_eq!(opacity(&rt), Some(1.));
    }
}
