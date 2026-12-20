//! Rune promotes a plain press handler to a button, even for an icon-only child.
//! Require the accessible name at the same call site as the action.
use super::Theme;
use rune::{El, IntoPressHandler};
use rune_kit::{Button, ButtonVariant};

pub(crate) trait NamedButton {
    fn button<M>(self, name: impl Into<String>, action: impl IntoPressHandler<M>) -> El;
}

impl NamedButton for El {
    fn button<M>(self, name: impl Into<String>, action: impl IntoPressHandler<M>) -> El {
        self.role("button")
            .label(name)
            .focusable(true)
            .on_press(action)
    }
}

impl Theme {
    /// Build when the toolbar changes, outside the live canvas transform.
    pub fn toolbar_button<M>(&self, label: &str, action: impl IntoPressHandler<M>) -> El {
        Button::new(label)
            .variant(ButtonVariant::Ghost)
            .on_press(action)
            .build(&self.kit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::icons::Symbol;

    #[test]
    fn icon_button_names_the_control() {
        let control = rune::el()
            .button("Close tab", |_: &mut ()| {})
            .child(Symbol::Close.draw(14., rune::Color::BLACK));
        assert_eq!(control.label_ref(), Some("Close tab"));
        assert_eq!(control.role_name(), "button");
    }
}
