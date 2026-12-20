//! Shared chrome. Keep Rune builders and typography inside hoop-design.
use crate::corners;
use crate::icons::Symbol;
use crate::spacing;
use crate::tooltip::Tooltip;
use crate::typography as typeface;
use hoop_domain::{Appearance, ProjectId, Provider, Sort};
pub use rune::TextEdit;
use rune::{Align, Color, Cursor, El, ScrollSpec, TextStyle, col, el, row, text, text_input};

mod projects;

#[derive(Clone, Copy)]
pub enum Action {
    Register,
    Open(ProjectId),
    Back,
    Settings,
    Appearance(Appearance),
    ToggleSort,
    Sort(Sort),
    ClearSearch,
    New,
    Create,
    Comments,
    CloseMenu,
    Threads,
    MoreThreads,
    Lookup(ProjectId),
    Choose(usize),
    Unlink,
    Ask(ProjectId, u64),
    DismissDelivery(ProjectId, u64),
}

pub trait Controls: 'static {
    fn tips(&mut self) -> &mut crate::tooltip::Tips;
    fn act(&mut self, action: Action);
    fn search(&mut self) -> &mut TextEdit;
    fn name(&mut self) -> &mut TextEdit;
}

pub struct Page(pub(crate) El);
impl From<Page> for El {
    fn from(p: Page) -> Self {
        p.0
    }
}

pub trait ProjectList: Controls {
    fn project_row(&self, index: usize) -> ProjectRow<'_>;
}

pub struct ProjectRow<'a> {
    pub id: ProjectId,
    pub name: &'a str,
    pub date: &'a str,
    pub provider: Option<Provider>,
}

pub struct Home<'a> {
    pub new_tab: bool,
    pub name_rejections: u64,
    pub name: Option<&'a TextEdit>,
    pub search: &'a TextEdit,
    pub sort: Sort,
    pub menu: bool,
    pub empty: bool,
}

#[derive(Clone, Copy)]
pub struct Chrome {
    pub(crate) dark: bool,
    pub(crate) bg: Color,
    pub(crate) fg: Color,
    pub(crate) muted: Color,
    pub(crate) line: Color,
    pub(crate) hover: Color,
    pub(crate) panel: Color,
    claude: Color,
    pub(crate) openai: Color,
}

pub(crate) fn label(value: &str, style: TextStyle, color: Color) -> El {
    text(value.to_owned()).font(style).color(color).truncate()
}

pub(crate) const BUTTON_SIZE: f32 = 36.;

impl Chrome {
    pub fn new(dark: bool) -> Self {
        let color = |d, l| Color::srgb(if dark { d } else { l });
        let muted = color(0xaaa49c, 0x726b62);
        Self {
            dark,
            // Let the row background show through, including on hover.
            claude: Color::srgb(0xd97757).alpha(0.75),
            openai: if dark {
                Color::WHITE.alpha(0.60)
            } else {
                Color::BLACK.alpha(0.56)
            },
            bg: color(0x151412, 0xfaf8f4),
            fg: color(0xfaf7f1, 0x211e1a),
            muted,
            line: color(0x302d28, 0xe6e1d9),
            hover: color(0x25231f, 0xf0ece5),
            panel: color(0x201e1b, 0xfffdf9),
        }
    }

    pub fn save_warning(&self, page: Page, (w, h): (f32, f32)) -> Page {
        let width = (w - 24.).clamp(1., 392.);
        let warning = col()
            .key("save-warning")
            .role("alert")
            .absolute((w - width) / 2., (h - 76.).max(0.))
            .w(width)
            .h(64.)
            .center()
            .gap(spacing::TIGHT)
            .radius(corners::FLOATING)
            .fill(self.fg)
            .child(label("Saving stopped", typeface::BODY, self.bg))
            .child(label(
                "Copy recent changes before restarting Hoop.",
                typeface::MENU,
                self.bg,
            ));
        Page(page.0.child(warning))
    }

    pub(crate) fn button<S: Controls>(
        &self,
        key: &'static str,
        title: &'static str,
        symbol: Symbol,
        action: Action,
    ) -> El {
        el().key(key)
            .label(title)
            .tip::<S>(title, rune::Side::Bottom)
            .role("button")
            .focusable(true)
            .cursor(Cursor::Pointer)
            .size(BUTTON_SIZE, BUTTON_SIZE)
            .radius(corners::CONTROL)
            .hover_fill(self.hover)
            .center()
            .child(symbol.draw(
                18.,
                if matches!(action, Action::Unlink) {
                    crate::accents::destructive(self.dark)
                } else {
                    self.fg
                },
            ))
            .on_press(move |s: &mut S| s.act(action))
    }

    fn header<S: Controls>(&self, width: f32, home: bool, name: Option<&TextEdit>) -> El {
        let start = if home {
            text("Hoop").font(typeface::HEADING).color(self.fg)
        } else {
            self.button::<S>("back", "Back to projects", Symbol::Back, Action::Back)
        };
        let mut bar = row()
            .key("page-header")
            .absolute(24., 12. + crate::tabs::HEIGHT)
            .w(width - 48.)
            .center_y()
            .child(start)
            .child(el().grow(1.));
        if home {
            bar = bar
                .gap(spacing::TIGHT)
                .child(self.new_project::<S>(width, name))
                .child(self.button::<S>(
                    "settings",
                    "Settings",
                    Symbol::Settings,
                    Action::Settings,
                ));
        }
        bar
    }

    pub(crate) fn option<S: Controls>(
        &self,
        key: &str,
        name: &str,
        active: bool,
        action: Action,
    ) -> El {
        let (style, radius) = if matches!(
            action,
            Action::Sort(_) | Action::MoreThreads | Action::DismissDelivery(..)
        ) {
            (typeface::MENU, corners::MENU_ITEM)
        } else {
            (typeface::CONTROL, corners::CONTROL)
        };
        let mut item = row()
            .key(key.to_owned())
            .w_full()
            .h(38.)
            .center_y()
            .px(spacing::ROW_INSET)
            .gap(spacing::STANDARD)
            .hover_fill(self.hover)
            .radius(radius)
            .role("button")
            .focusable(true)
            .label(name.to_owned())
            .cursor(Cursor::Pointer)
            .on_press(move |s: &mut S| s.act(action))
            .child(label(name, style, self.fg).grow(1.));
        if active {
            if matches!(action, Action::Appearance(_)) {
                item = item.fill(self.hover);
            }
            item = item.child(Symbol::Selected.draw(16., self.fg));
        }
        item
    }

    pub fn restore_error(&self) -> Page {
        Page(el().w_full().h_full().fill(self.bg).center().child(label(
            "Could not read the saved canvases. Reopen Hoop to try again.",
            typeface::BODY,
            self.fg,
        )))
    }

    pub(crate) fn provider_mark(&self, provider: Provider, size: f32) -> El {
        match provider {
            Provider::Codex => Symbol::ChatGpt.draw(size, self.openai),
            Provider::ClaudeCode => Symbol::Claude.draw(size, self.claude),
            Provider::OpenCode | Provider::Pi | Provider::Amp | Provider::Antigravity => {
                Symbol::Link.draw(size, self.muted)
            }
        }
    }

    pub fn settings<S: Controls>(&self, size: (f32, f32), mode: Appearance) -> Page {
        let mut group = col()
            .gap(spacing::TIGHT)
            .child(label("Appearance", typeface::BODY, self.muted).h(32.));
        for (key, title, value) in [
            ("system", "System", Appearance::System),
            ("light", "Light", Appearance::Light),
            ("dark", "Dark", Appearance::Dark),
        ] {
            group =
                group.child(self.option::<S>(key, title, mode == value, Action::Appearance(value)));
        }
        self.detail::<S>(size, "Settings", group)
    }

    pub fn welcome<S: Controls>(&self, (w, h): (f32, f32), name: &TextEdit) -> Page {
        let width = (w - 48.).clamp(1., 500.);
        let ready = !name.text.trim().is_empty();
        let input = text_input(name, typeface::HEADING)
            .key("profile-name")
            .label("Your name")
            .autofocus()
            .single_line()
            .placeholder("Your name", self.muted)
            .color(self.fg)
            .align(Align::Center)
            .align_y(Align::Center)
            .w_full()
            .h(56.)
            .on_edit(S::name)
            .on_submit(|s: &mut S, _| s.act(Action::Register));
        let next = el()
            .key("continue")
            .role("button")
            .label("Continue")
            .focusable(ready)
            .cursor(if ready {
                Cursor::Pointer
            } else {
                Cursor::Default
            })
            .radius(corners::CONTROL)
            .px(spacing::PROFILE_INSET)
            .h(42.)
            .center()
            .fill(if ready { self.fg } else { self.hover })
            .child(label(
                "Continue",
                typeface::BODY,
                if ready { self.bg } else { self.muted },
            ))
            .on_press(|s: &mut S| s.act(Action::Register));
        let form = col()
            .w(width)
            .gap(spacing::PROFILE_FORM)
            .child(
                text("What's your name?")
                    .font(typeface::DISPLAY)
                    .color(self.fg)
                    .align(Align::Center)
                    .w_full()
                    .wrap(),
            )
            .child(
                col()
                    .w_full()
                    .child(input)
                    .child(el().w_full().h(1.).fill(self.line)),
            )
            .child(row().w_full().center().child(next));
        Page(
            el().w_full()
                .h_full()
                .fill(self.bg)
                .center()
                .child(
                    el().max_h((h - crate::tabs::HEIGHT * 2.).max(1.))
                        .scroll(ScrollSpec::default())
                        .child(form),
                )
                .child(
                    el().absolute(0., 0.)
                        .w_full()
                        .h(crate::tabs::HEIGHT)
                        .window_drag(),
                ),
        )
    }

    fn detail<S: Controls>(&self, (w, h): (f32, f32), title: &str, content: El) -> Page {
        let width = (w - 64.).clamp(220., 388.);
        Page(
            el().w_full()
                .h_full()
                .fill(self.bg)
                .on_escape(|s: &mut S, _| s.act(Action::Back))
                .child(self.header::<S>(w, false, None))
                .child(
                    col()
                        .key("detail-content")
                        .absolute((w - width) * 0.5, (h * 0.21).clamp(72., 200.))
                        .w(width)
                        .gap(spacing::DETAIL_HEADER)
                        .child(row().center().h(56.).child(label(
                            title,
                            typeface::PAGE_TITLE,
                            self.fg,
                        )))
                        .child(content),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::Chrome;

    #[test]
    fn provider_marks_keep_original_colors_under_partial_opacity() {
        use rune::Color;
        for dark in [true, false] {
            let chrome = Chrome::new(dark);
            let mono = if dark { Color::WHITE } else { Color::BLACK };
            for (mark, original) in [
                (chrome.claude, Color::srgb(0xd97757)),
                (chrome.openai, mono),
            ] {
                assert_eq!(mark.alpha(1.), original);
                assert!(mark.a > 0. && mark.a < 1.);
            }
        }
    }
}
