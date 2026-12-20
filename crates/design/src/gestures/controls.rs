use super::*;
use rune::{Align, Beat, Easing, HasPopup, Sequence, Side};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FrameMenu {
    Actions,
    Breakpoints,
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

pub(super) struct Layout {
    pub title: f32,
    pub actions: bool,
    favorite: bool,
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
        // Keep a drag target beside the menus. At overview zoom only the
        // selected frame may expand its title beyond its own width.
        let menus = if self.breakpoints.is_empty() {
            BUTTON
        } else {
            2. * BUTTON
        };
        let minimum = menus + BUTTON;
        let mut w = rect.width as f32;
        if selected || self.menu.is_some() {
            w = w.max(minimum);
        }
        let actions = w >= minimum;
        let favorite = w >= minimum + BUTTON;
        let buttons = if favorite {
            menus + BUTTON
        } else if actions {
            menus
        } else {
            0.
        };
        Layout {
            title: w - buttons,
            actions,
            favorite,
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
        layout: Layout,
    ) -> El {
        let icon = |offset: f32, suffix: &str, title: &str, action: FrameAction| {
            el().key(format!("{key}-{suffix}"))
                .role("button")
                .label(title.to_owned())
                .focusable(true)
                .cursor(Cursor::Pointer)
                .center()
                .radius(corners::CONTROL)
                .hover_fill(c.hover)
                .on_press(move |s: &mut S| s.frame_action(id, action))
                .absolute(layout.right - offset, layout.top)
                .size(BUTTON, BUTTON)
        };
        let trigger = |offset, suffix, title: &'static str, menu, symbol: Symbol| {
            let open = self.menu == Some(menu)
                || (menu == FrameMenu::Actions && self.menu == Some(FrameMenu::ConfirmDelete));
            let button = icon(offset, suffix, title, FrameAction::Menu(Some(menu)))
                .has_popup(HasPopup::Menu)
                .expanded(open)
                .tip::<S>(title, Side::Bottom)
                .child(symbol.draw(16., if open { c.fg } else { c.muted }));
            if open { button.fill(c.hover) } else { button }
        };
        let has_widths = !self.breakpoints.is_empty();
        let offset = if layout.favorite { 2. * BUTTON } else { BUTTON };
        world = world.child(trigger(
            if has_widths { offset + BUTTON } else { offset },
            "more",
            "Frame actions",
            FrameMenu::Actions,
            Symbol::FrameActions,
        ));
        if has_widths {
            world = world.child(trigger(
                offset,
                "breakpoints",
                "Breakpoints",
                FrameMenu::Breakpoints,
                Symbol::Breakpoints,
            ));
        }
        if layout.favorite {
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
            world = world.child(heart);
        }
        world
    }

    pub(super) fn popover<S: Interaction>(
        &self,
        id: FrameId,
        c: Chrome,
        key: &str,
        name: &str,
        layout: &Layout,
        menu: FrameMenu,
    ) -> El {
        let (panel_key, anchor, width) = match menu {
            FrameMenu::Actions => ("frame-menu", "more", 184.),
            FrameMenu::Breakpoints => ("frame-breakpoints", "breakpoints", 132.),
            FrameMenu::ConfirmDelete => ("frame-confirm", "more", 224.),
        };
        let trigger = format!("{key}-{anchor}");
        let confirm = menu == FrameMenu::ConfirmDelete;
        let mut panel = col()
            .key(panel_key)
            .modal(true, move |s: &mut S| {
                s.frame_action(id, FrameAction::Menu(None))
            })
            .focus_return(trigger.clone())
            .anchored_fit(trigger, Side::Bottom, Align::End, 6.)
            .anchored_unscaled()
            .anchored_margin(12.)
            .scroll(rune::ScrollSpec::default())
            .w(width)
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
                .focusable(true)
                .autofocus()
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
                .child(item(
                    "confirm-delete",
                    "Delete frame",
                    Some(Symbol::Delete),
                    FrameAction::Delete,
                ));
        }
        if menu == FrameMenu::Breakpoints {
            panel = panel.role("menu").label("Breakpoints").focus_group();
            for &width in self.breakpoints {
                let active = self.width == f64::from(width);
                panel = panel.child(
                    item(
                        &format!("width-{width}"),
                        &format!("{width} px"),
                        active.then_some(Symbol::Selected),
                        FrameAction::Width(width),
                    )
                    .role("menuitemradio")
                    .checked(active),
                );
            }
            return panel;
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
            ))
            .child(item(
                "info",
                "Frame details",
                Some(Symbol::Info),
                FrameAction::Info,
            ));
        if !layout.favorite {
            panel = panel.child(item(
                "favorite",
                crate::tooltip::favorite_label(self.favorite),
                Some(self.favorite_icon()),
                FrameAction::Favorite,
            ));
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
