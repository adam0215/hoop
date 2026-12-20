use super::*;
use crate::spacing;
use crate::tooltip::{Subject, Tooltip};
use hoop_domain::{ProjectId, Provider};

#[derive(Clone, Copy)]
pub enum DeliveryWarning {
    Failed,
    Unconfirmed,
}

pub struct ThreadView<'a> {
    pub project: ProjectId,
    pub generation: u64,
    pub provider: Option<Provider>,
    pub thread_id: Option<&'a str>,
    pub warning: Option<DeliveryWarning>,
    pub title: &'a str,
    pub status: &'a str,
    pub action: Option<&'a str>,
    pub menu: Option<&'a [Choice]>,
    pub more: bool,
}

pub struct Choice {
    pub name: String,
    pub id: String,
    pub detail: String,
}

impl Chrome {
    pub(super) fn connection<S: Controls>(
        &self,
        view: &ThreadView<'_>,
        compact: bool,
        follow: rune::El,
    ) -> rune::El {
        let id = view.project;
        let generation = view.generation;
        let mut group = row()
            .center_y()
            .gap(spacing::TIGHT)
            .child(
                el().key("threads")
                    .label(if view.provider.is_some() {
                        "Linked thread"
                    } else {
                        "Link thread"
                    })
                    .role("button")
                    .focusable(true)
                    .cursor(Cursor::Pointer)
                    .size(BUTTON_SIZE, BUTTON_SIZE)
                    .radius(corners::CONTROL)
                    .hover_fill(self.hover)
                    .center()
                    .on_hover(move |s: &mut S| s.act(Action::Lookup(id)))
                    .live_tip::<S>(Subject::Thread(id), rune::Side::Bottom)
                    .on_press(|s: &mut S| s.act(Action::Threads))
                    .child(
                        if view.provider.is_some() {
                            Symbol::Link
                        } else {
                            Symbol::AddLink
                        }
                        .draw(
                            18.,
                            if view.provider.is_some() {
                                self.fg
                            } else {
                                self.muted
                            },
                        ),
                    ),
            )
            .child(follow);
        if let Some(action) = view.action {
            let mut button = row()
                .key(format!("ask-agent-{}-{generation}", id.0))
                .label(action.to_owned())
                .live_tip::<S>(Subject::Ask(id), rune::Side::Bottom)
                .role("button")
                .focusable(true)
                .cursor(Cursor::Pointer)
                .h(BUTTON_SIZE)
                .px(spacing::ROOMY)
                .center()
                .radius(corners::CONTROL)
                .hover_fill(self.hover)
                .on_press(move |s: &mut S| s.act(Action::Ask(id, generation)));
            if compact {
                button = button.child(Symbol::Send.draw(16., self.fg));
            } else {
                button = button.child(label(action, typeface::TOOLBAR, self.fg));
            }
            group = group
                .child(
                    el().key("review-divider")
                        .size(1., 16.)
                        .fill(self.line)
                        .a11y_hidden(),
                )
                .child(button);
        } else if let Some(reason) = view.warning {
            let color = crate::accents::alignment(self.dark);
            let mut warning = row()
                .key("delivery-warning")
                .label(view.status.to_owned())
                .tip::<S>(view.status.to_owned(), rune::Side::Bottom)
                .role("button")
                .focusable(true)
                .cursor(Cursor::Pointer)
                .h(BUTTON_SIZE)
                .px(spacing::COMPACT)
                .gap(spacing::COMPACT)
                .center_y()
                .radius(corners::CONTROL)
                .hover_fill(self.hover)
                .on_press(|s: &mut S| s.act(Action::Threads))
                .child(Symbol::Info.draw(16., color));
            if !compact {
                let title = match reason {
                    DeliveryWarning::Failed => "Not sent",
                    DeliveryWarning::Unconfirmed => "Delivery unknown",
                };
                warning = warning.child(label(title, typeface::TOOLBAR, color));
            }
            group = group.child(warning);
        } else if view.provider.is_some() && !compact && !view.status.is_empty() {
            group = group
                .child(label(view.status, typeface::TOOLBAR, self.muted).max_w(116.))
                .child(el().w(6.));
        }
        group
    }

    pub(super) fn thread_menu<S: Controls>(
        &self,
        view: &ThreadView<'_>,
        choices: &[Choice],
        size: (f32, f32),
    ) -> rune::El {
        let mut menu = col()
            .key("thread-menu")
            .role("menu")
            .label("Project thread")
            .modal(true, |s: &mut S| s.act(Action::CloseMenu))
            .focus_return("threads")
            .anchored(
                "threads",
                rune::Side::Bottom,
                rune::Align::Start,
                corners::CONTROL_INSET + 6.,
            )
            .anchored_margin(16.)
            .w((size.0 - 32.).clamp(1., 316.))
            .max_h((size.1 - 88. - crate::tabs::HEIGHT).max(40.))
            .scroll(ScrollSpec::default())
            .padding(corners::MENU_INSET)
            .radius(corners::FLOATING)
            .border(1., self.line)
            .fill(self.panel);
        menu = menu.child(
            row()
                .w_full()
                .px(spacing::ROW_INSET)
                .mt(8.)
                .center_y()
                .gap(spacing::ROOMY)
                .child(
                    label(view.title, typeface::BODY, self.fg)
                        .key("thread-heading")
                        .min_w(0.)
                        .grow(1.),
                )
                .child(
                    self.provider_mark(view.provider.unwrap_or(Provider::Codex), 17.)
                        .key("thread-provider"),
                ),
        );
        if let Some(key) = view.thread_id {
            menu = menu.child(
                label(key, typeface::CAPTION, self.muted)
                    .key("thread-id")
                    .tip::<S>(key.to_owned(), rune::Side::Bottom)
                    .px(spacing::ROW_INSET)
                    .mt(4.)
                    .w_full(),
            );
        }
        if !view.status.is_empty() {
            menu = menu.child(
                rune::text(view.status.to_owned())
                    .key("thread-status")
                    .wrap()
                    .font(typeface::CAPTION)
                    .color(self.muted)
                    .px(spacing::ROW_INSET)
                    .mt(4.),
            );
        }
        if let Some(reason) = view.warning {
            menu = menu.child(self.option::<S>(
                "dismiss-delivery",
                match reason {
                    DeliveryWarning::Failed => "Dismiss",
                    DeliveryWarning::Unconfirmed => "I checked the thread",
                },
                false,
                Action::DismissDelivery(view.project, view.generation),
            ));
        }
        if view.provider.is_some() {
            return menu.child(
                row()
                    .w_full()
                    .mt(6.)
                    .pl(12.)
                    .center_y()
                    .child(
                        label(
                            "Linked",
                            typeface::TOOLBAR,
                            crate::accents::linked(self.dark),
                        )
                        .key("linked")
                        .grow(1.),
                    )
                    .child(
                        self.button::<S>("unlink", "Unlink thread", Symbol::Unlink, Action::Unlink)
                            .radius(corners::MENU_ITEM),
                    ),
            );
        }
        if !choices.is_empty() {
            menu = menu.child(
                label("Recent Codex threads", typeface::METADATA, self.muted)
                    .px(spacing::ROW_INSET)
                    .mt(10.),
            );
        }
        for (i, c) in choices.iter().enumerate() {
            menu = menu.child(
                col()
                    .w_full()
                    .h(52.)
                    .padding(spacing::ROOMY)
                    .gap(spacing::THREAD_LINES)
                    .key(format!("choose-{i}"))
                    .role("button")
                    .focusable(true)
                    .label(c.name.clone())
                    .tip::<S>(c.id.clone(), rune::Side::Bottom)
                    .radius(corners::MENU_ITEM)
                    .hover_fill(self.hover)
                    .cursor(Cursor::Pointer)
                    .on_press(move |s: &mut S| s.act(Action::Choose(i)))
                    .child(label(&c.name, typeface::MENU, self.fg).w_full())
                    .child(label(&c.detail, typeface::METADATA, self.muted).w_full()),
            );
        }
        if view.more {
            menu = menu.child(self.option::<S>(
                "more-threads",
                "View more",
                false,
                Action::MoreThreads,
            ));
        }
        menu.child(el().h(8.))
    }
}
