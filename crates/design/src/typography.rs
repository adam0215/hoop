//! Geist Serif uses Rune's default font slot. Dimensions are logical points.
//! Tracking is additive, so zero preserves the face's own spacing.
use rune::TextStyle;

const fn style(size: f32, weight: f32, leading: f32, tracking: f32) -> TextStyle {
    TextStyle::new(size, weight).lh(leading).tracking(tracking)
}

pub const DISPLAY: TextStyle = style(46., 400., 58., 0.);
pub const PAGE_TITLE: TextStyle = style(40., 400., 50., 0.);
pub const HEADING: TextStyle = style(24., 400., 30., 0.);
pub const LARGE_INPUT: TextStyle = style(18., 400., 23., 0.);
pub const BODY: TextStyle = style(16., 400., 20., 0.);
pub const CONTROL: TextStyle = style(15., 400., 19., 0.);
pub const MENU: TextStyle = style(14., 400., 18., 0.);
pub const TOOLBAR: TextStyle = style(13., 500., 20., 0.);
pub const CAPTION: TextStyle = style(13., 400., 16., 0.);
pub const METADATA: TextStyle = style(12., 400., 15., 0.);
pub const FRAME_LABEL: TextStyle = style(11., 500., 12., 0.);
