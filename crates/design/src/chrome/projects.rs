use super::{
    Action, BUTTON_SIZE, Chrome, Controls, Home, Page, ProjectList, ProjectRow, TextEdit, label,
};
use crate::spacing;
use crate::{corners, icons::Symbol, tooltip::Tooltip, typography as typeface};
use hoop_domain::{Provider, Sort};
use rune::{Align, Color, Cursor, El, ScrollSpec, col, el, row, text, text_input};

fn sort_label(sort: Sort) -> &'static str {
    match sort {
        Sort::Name => "Name",
        Sort::Newest => "Newest first",
        Sort::Oldest => "Oldest first",
    }
}

impl Chrome {
    fn project_item<S: Controls>(&self, project: ProjectRow<'_>) -> El {
        let id = project.id;
        let mut meta = row().gap(spacing::ICON_LABEL).h(18.).center_y();
        if let Some(provider) = project.provider {
            let mut mark = el().size(16., 16.).center().child(
                self.provider_mark(provider, 13.)
                    .key(format!("thread-{}", id.0))
                    .live_tip::<S>(crate::tooltip::Subject::Thread(id), rune::Side::Bottom),
            );
            if provider == Provider::Codex {
                mark = mark.on_hover_change(move |s: &mut S, inside, _| {
                    if inside {
                        s.act(Action::Lookup(id))
                    }
                });
            }
            meta = meta.child(mark);
        }
        let info = col()
            .min_w(0.)
            .grow(1.)
            .gap(spacing::TIGHT)
            .child(label(project.name, typeface::BODY, self.fg).w_full())
            .child(meta.child(label(project.date, typeface::METADATA, self.muted)));
        row()
            .key(format!("project-{}", id.0))
            .role("button")
            .label(project.name.to_owned())
            .cursor(Cursor::Pointer)
            .focusable(true)
            .w_full()
            .h(76.)
            .gap(spacing::STANDARD)
            .px(spacing::ROW_INSET)
            .radius(corners::ROW)
            .hover_fill(self.hover)
            .center_y()
            .on_press(move |s: &mut S| s.act(Action::Open(id)))
            .child(info)
            .child(Symbol::Open.draw(16., self.muted))
    }

    pub fn home<S: ProjectList>(
        &self,
        (w, h): (f32, f32),
        home: Home<'_>,
        rows: Vec<usize>,
    ) -> Page {
        let width = (w - 56.).clamp(240., 500.);
        let left = (w - width) * 0.5;
        let y = (h * 0.19).clamp(92., 200.);
        let mut root = el()
            .w_full()
            .h_full()
            .fill(self.bg)
            .child(self.header::<S>(w, true, home.name));
        if home.name.is_some() {
            root = root.on_escape(|s: &mut S, _| s.act(Action::Back));
            if home.name_rejections > 0 {
                root = root.child(
                    label(
                        "Enter to create · Esc to cancel",
                        typeface::CAPTION,
                        self.muted,
                    )
                    // Remount on each blocked navigation so repeated clicks return focus too.
                    .key(format!("project-name-hint-{}", home.name_rejections))
                    .transition(rune::Transition::none())
                    .anchored("project-creator", rune::Side::Bottom, Align::Center, 6.)
                    .on_mount(|_: &mut S, tx| tx.focus("title", false)),
                );
            }
        }
        let heading = row()
            .key("projects-heading")
            .absolute(left, y)
            .w(width)
            .h(60.)
            .center()
            .child(
                text(if home.new_tab { "New Tab" } else { "Projects" })
                    .font(typeface::DISPLAY)
                    .color(self.fg),
            );
        root = root.child(heading);
        if home.empty {
            return Page(
                root.child(
                    self.empty_projects::<S>(width, (h - y - 76.).max(1.))
                        .absolute(left, y + 66.),
                ),
            );
        }
        let mut search = row()
            .key("projects-filter")
            .absolute(left, y + 90.)
            .w(width)
            .px(spacing::ROW_INSET)
            .h(38.)
            .gap(spacing::STANDARD)
            .center_y()
            .child(Symbol::Search.draw(16., self.muted))
            .child(
                text_input(home.search, typeface::CONTROL)
                    .single_line()
                    .key("search")
                    .label("Search projects")
                    .placeholder("Search projects", self.muted)
                    .color(self.fg)
                    .grow(1.)
                    .min_w(0.)
                    .h(34.)
                    .align_y(Align::Center)
                    .on_edit(S::search),
            );
        if !home.search.text.is_empty() {
            search = search.child(self.button::<S>(
                "clear",
                "Clear search",
                Symbol::Close,
                Action::ClearSearch,
            ));
        }
        let sort = row()
            .key("sort")
            .role("button")
            .label("Sort projects")
            .cursor(Cursor::Pointer)
            .focusable(true)
            .gap(spacing::COMPACT)
            .h(34.)
            .center_y()
            .on_press(|s: &mut S| s.act(Action::ToggleSort))
            .child(label(sort_label(home.sort), typeface::MENU, self.muted))
            .child(Symbol::Sort.draw(14., self.muted));
        root = root.child(search.child(sort));
        let mut list = col()
            .absolute(left, y + 142.)
            .w(width)
            .h((h - y - 172.).max(60.))
            .key("projects")
            .scroll(ScrollSpec::default());
        if !rows.is_empty() {
            let chrome = *self;
            let rows = std::rc::Rc::new(rows);
            let keys = rows.clone();
            let content = col()
                .key("project-rows")
                .w_full()
                .growth(rune::GrowthSpec::default())
                .virtual_rows(
                    rows.len(),
                    77.,
                    move |s: &S, i| format!("row-{}", s.project_row(keys[i]).id.0).into(),
                    move |s: &S, i| {
                        let mut container = col().w_full();
                        if i > 0 {
                            container = container.child(
                                row()
                                    .w_full()
                                    .px(spacing::ROW_INSET)
                                    .h(1.)
                                    .child(el().w_full().h(1.).fill(chrome.line)),
                            );
                        }
                        container.child(chrome.project_item::<S>(s.project_row(rows[i])))
                    },
                );
            list = list.child(content);
        } else {
            let empty = label("No matching projects", typeface::CONTROL, self.muted);
            list = list.child(row().center().w_full().h(110.).child(empty));
        }
        root = root.child(list);
        if home.menu {
            let mut menu = col()
                .key("sort-menu")
                .role("menu")
                .label("Sort projects")
                .modal(true, |s: &mut S| s.act(Action::CloseMenu))
                .focus_return("sort")
                .absolute(left + width - 174., y + 128.)
                .w(174.)
                .padding(corners::MENU_INSET)
                .radius(corners::FLOATING)
                .border(1., self.line)
                .fill(self.panel);
            for (key, sort) in [
                ("newest", Sort::Newest),
                ("oldest", Sort::Oldest),
                ("name", Sort::Name),
            ] {
                menu = menu.child(self.option::<S>(
                    key,
                    sort_label(sort),
                    home.sort == sort,
                    Action::Sort(sort),
                ));
            }
            root = root.child(menu);
        }
        Page(root)
    }

    pub(super) fn new_project<S: Controls>(&self, width: f32, name: Option<&TextEdit>) -> El {
        let expanded = (width - 164.).clamp(BUTTON_SIZE, 300.);
        // The flexible spacer keeps this control's right edge beside Settings.
        let control = row()
            .key("project-creator")
            .h(BUTTON_SIZE)
            .animated_width(
                if name.is_some() {
                    expanded
                } else {
                    BUTTON_SIZE
                },
                rune::Spring::new(0.23, 0.),
            )
            .center_y()
            // Only the width animates. Don't cross-fade the old plus over the check.
            .child_exit(rune::Transition::none())
            .clip_rounded(corners::FLOATING);
        let Some(name) = name else {
            return control.child(self.button::<S>(
                "new",
                "New project",
                Symbol::Create,
                Action::New,
            ));
        };
        let ready = !name.text.trim().is_empty();
        let face = BUTTON_SIZE - 2. * corners::MENU_INSET;
        let accent = if self.dark { Color::WHITE } else { self.fg };
        let submit = el()
            .key("create")
            .role("button")
            .label("Create project")
            .transition(rune::Transition::none())
            .size(BUTTON_SIZE, BUTTON_SIZE)
            .center()
            .child(
                el().size(face, face)
                    .radius(corners::MENU_ITEM)
                    .fill(if ready { accent } else { self.line })
                    .center()
                    .child(
                        Symbol::ConfirmProject.draw(18., if ready { self.bg } else { self.muted }),
                    ),
            );
        let submit = if ready {
            submit
                .tip::<S>("Create project", rune::Side::Bottom)
                .focusable(true)
                .cursor(Cursor::Pointer)
                .press_scale(0.94)
                .on_press(|s: &mut S| s.act(Action::Create))
        } else {
            submit.disabled(true)
        };
        let input = text_input(name, typeface::CONTROL)
            .key("title")
            .autofocus()
            .label("Project name")
            .single_line()
            .min_w(1.)
            .grow(1.)
            .h(32.)
            .align_y(Align::Center)
            .color(self.fg)
            .placeholder("Project name", self.muted)
            .on_edit(S::name)
            .on_submit(|s: &mut S, _| s.act(Action::Create));
        control
            .fill(self.panel)
            .border(1., self.line)
            .radius(corners::FLOATING)
            .pr(12.)
            .gap(spacing::TIGHT)
            .child(submit)
            .child(input)
    }

    fn empty_projects<S: Controls>(&self, width: f32, room: f32) -> El {
        let mut content = col()
            .key("empty-projects")
            .w(width)
            .h((room * 0.82).max(86.))
            .center()
            .gap(spacing::EMPTY_STATE);
        if room > 240. {
            content = content.child(self.sample_stack());
        }
        content.child(
            row()
                .key("start")
                .role("button")
                .label("Create a project")
                .focusable(true)
                .cursor(Cursor::Pointer)
                .center()
                .gap(spacing::ROW_INSET)
                .h(60.)
                .px(spacing::ACTION_INSET)
                .radius(corners::PANEL)
                .hover_fill(self.hover)
                .child(Symbol::Create.draw(22., self.muted))
                .child(label(
                    "Create your first project",
                    typeface::HEADING,
                    self.fg,
                ))
                .on_press(|s: &mut S| s.act(Action::New)),
        )
    }

    fn sample_stack(&self) -> El {
        // Three small print studies in the same palette as the review avatars.
        let mut stack = el().size(244., 152.).a11y_hidden();
        // Keep the first paint compatible with Rune's CPU startup renderer.
        for (x, y, index) in [(12., 23., 4), (136., 23., 7), (74., 6., 1)] {
            let (paper, ink) = crate::accents::avatar(hoop_domain::UserId(index), self.dark);
            let mut print = el()
                .absolute(8., 8.)
                .size(80., 94.)
                .fill(paper.alpha(0.42))
                .clip_soft(corners::FRAME)
                .radius(corners::FRAME);
            let disc = |x, y, diameter, alpha| {
                el().absolute(x, y)
                    .size(diameter, diameter)
                    .radius(corners::CIRCLE)
                    .fill(ink.alpha(alpha))
            };
            match index {
                4 => {
                    print = print.child(disc(15., 18., 30., 0.38));
                    for step in 0..6 {
                        print = print.child(
                            el().absolute(0., 54. + step as f32 * 7.)
                                .size(80., 2.)
                                .fill(ink.alpha(0.22)),
                        );
                    }
                }
                7 => {
                    for step in 0..7 {
                        let inset = step as f32 * 6.;
                        print = print.child(
                            el().absolute(inset - 18., inset)
                                .size(94. - 2. * inset, 94. - 2. * inset)
                                .radius(corners::CIRCLE)
                                .border(2., ink.alpha(0.32)),
                        );
                    }
                }
                _ => {
                    print = print
                        .child(disc(46., 15., 18., 0.50))
                        .child(disc(-34., 44., 108., 0.19))
                        .child(disc(18., 59., 106., 0.21))
                }
            }
            stack = stack.child(
                el().absolute(x, y)
                    .size(96., 122.)
                    .radius(corners::FLOATING)
                    .border(1., self.line)
                    .fill(self.panel)
                    .child(print)
                    .child(el().absolute(8., 110.).size(36., 2.).fill(self.line)),
            );
        }
        stack
    }
}
