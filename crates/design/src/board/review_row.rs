use super::{
    AVATAR_OVERLAP, BUBBLE_X, ReviewKind, ReviewRow, SidebarControls, notch, review,
    single_line_width,
};
use crate::{
    chrome::{Chrome, label},
    corners,
    icons::Symbol,
    spacing,
    tooltip::Tooltip,
    typography as typeface,
};
use rune::{Cursor, col, el, row};

impl Chrome {
    pub(super) fn review<S: SidebarControls>(
        &self,
        item: ReviewRow<'_>,
        width: f32,
        size: (f32, f32),
    ) -> rune::El {
        let frame = item.frame;
        let focus = move |s: &mut S| s.review_frame(frame, size);
        let time = label(&item.time, typeface::METADATA, self.muted);
        let (id, iteration, solved, expanded, author) = match item.kind {
            ReviewKind::Comment {
                id,
                iteration,
                solved,
                expanded,
                author,
            } => (id, iteration, solved, expanded, author),
            ReviewKind::Revision {
                commit,
                iteration,
                current,
                available,
            } => {
                let key = format!("{commit}-{}", frame.number);
                let mut header = row()
                    .w_full()
                    .center_y()
                    .gap(spacing::STANDARD)
                    .child(
                        row()
                            .gap(spacing::TIGHT)
                            .center_y()
                            .key(format!("iteration-{key}"))
                            .label(format!("Iteration {iteration}"))
                            .tip::<S>("Iteration", rune::Side::Bottom)
                            .child(Symbol::Iteration.draw(14., self.muted))
                            .child(label(&format!("v{iteration}"), typeface::TOOLBAR, self.fg)),
                    )
                    .child(
                        label(item.frame_name, typeface::CONTROL, self.fg)
                            .min_w(0.)
                            .grow(1.)
                            .key(format!("revision-name-{key}"))
                            .tip_if_cut::<S>(item.frame_name, typeface::CONTROL),
                    );
                if available {
                    header = header.child(self.version_actions::<S>(
                        frame,
                        item.frame_name,
                        iteration,
                        current,
                    ));
                }
                let mut meta = row().gap(spacing::STANDARD).center_y().child(time);
                if current {
                    meta = meta.child(label("Current", typeface::METADATA, self.fg));
                }
                if !available {
                    meta = meta.child(label("Unavailable", typeface::METADATA, self.muted));
                }
                let mut card = col()
                    .key(format!("revision-{key}"))
                    .label(format!("Go to {}, iteration {iteration}", item.frame_name))
                    .role("button")
                    .focusable(true)
                    .cursor(Cursor::Pointer)
                    .w_full()
                    .pl(12.)
                    .pr(corners::CONTROL_INSET)
                    .pt(corners::CONTROL_INSET)
                    .pb(10.)
                    .gap(spacing::TIGHT)
                    .fill(self.bg)
                    .radius(corners::FLOATING)
                    .hover_fill(self.hover)
                    .on_press(focus)
                    .child(header.h(28.));
                if !item.body.is_empty() {
                    card = card.child(
                        rune::text(item.body.to_owned())
                            .font(typeface::MENU)
                            .color(self.fg)
                            .pr(8.)
                            .w_full()
                            .wrap()
                            .max_lines(2),
                    );
                }
                if available && !current {
                    card = card.on_hover_change(move |s: &mut S, inside, tx| {
                        tx.instant();
                        s.hover_version(frame, iteration, inside);
                    });
                }
                return card.child(meta);
            }
        };
        let (name, initials, (fill, ink)) = match author {
            Some((user, name, initials)) => {
                (name, initials, crate::accents::avatar(user, self.dark))
            }
            None => ("Unknown author", "?", (self.line, self.fg)),
        };
        let avatar = el()
            .size(2. * corners::AVATAR, 2. * corners::AVATAR)
            .radius(corners::AVATAR)
            .fill(fill)
            .center()
            .label(name.to_owned())
            .key(format!("avatar-{id}"))
            .tip::<S>(name, rune::Side::Top)
            .child(label(initials, typeface::TOOLBAR, ink));
        let header = row()
            .w_full()
            .pl(BUBBLE_X)
            .gap(spacing::STANDARD)
            .center_y()
            .child(avatar)
            .child(
                label(item.frame_name, typeface::CAPTION, self.muted)
                    .key(format!("comment-frame-{id}"))
                    .min_w(0.)
                    .grow(1.)
                    .role("button")
                    .label(format!("Go to {}", item.frame_name))
                    .focusable(true)
                    .cursor(Cursor::Pointer)
                    .tip_if_cut::<S>(item.frame_name, typeface::CAPTION)
                    .on_press(focus),
            )
            .child(
                label(&format!("v{iteration}"), typeface::METADATA, self.muted)
                    .key(format!("comment-iteration-{id}"))
                    .label(format!("Iteration {iteration}")),
            )
            .child(
                self.review_actions::<S>(id, solved, false)
                    .group_opacity(0., 1.),
            )
            .child(time);

        let limit = (width - 2. * BUBBLE_X).max(1.);
        let (natural, height) = rune::text::measure(item.body, &[], typeface::BODY, Some(limit));
        let leading = typeface::BODY.line_height;
        let wrapped = height > leading + 0.5;
        let long = height > leading * 3. + 0.5;
        let width = if wrapped {
            width
        } else {
            single_line_width(natural, width)
        };
        let height = if !expanded && long {
            leading * 3.
        } else {
            height
        };
        let background = notch::background(
            width,
            height + 2. * corners::BUBBLE_PADDING,
            corners::bubble(wrapped),
            self.bg,
        );
        let mut bubble = el()
            .key(format!("comment-{id}"))
            .mt(-AVATAR_OVERLAP)
            .w(width)
            .child(background)
            .child(
                rune::text(item.body.to_owned())
                    .px(BUBBLE_X)
                    .py(corners::BUBBLE_PADDING)
                    .w_full()
                    .wrap()
                    .max_lines(if expanded { 0 } else { 3 })
                    .color(self.fg)
                    .font(typeface::BODY),
            );
        if long {
            bubble = bubble
                .role("button")
                .label(if expanded {
                    "Collapse comment"
                } else {
                    "Expand comment"
                })
                .focusable(true)
                .cursor(review::expand_cursor(expanded))
                .on_press(move |s: &mut S| s.expand_comment(id));
        }
        let mut card = col()
            .key(format!("review-{id}"))
            .w_full()
            .hover_group()
            .child(
                col()
                    .w_full()
                    .opacity(if solved { 0.5 } else { 1. })
                    .child(header)
                    .child(bubble),
            );
        if solved {
            card = card.child(
                row()
                    .pl(BUBBLE_X)
                    .mt(5.)
                    .center_y()
                    .gap(spacing::TIGHT)
                    .child(Symbol::Selected.draw(14., self.muted))
                    .child(label("Solved", typeface::METADATA, self.muted)),
            );
        }
        card
    }
}
