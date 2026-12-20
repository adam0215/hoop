//! Shared corner radii and the spacing that keeps nested curves concentric.
pub const SQUARE: f32 = 0.;
pub const CIRCLE: f32 = 999.;
pub const FRAME: f32 = 4.;
pub const ROW: f32 = 10.;
pub const FLOATING: f32 = 12.;
pub const PANEL: f32 = 16.;

pub const CONTROL_INSET: f32 = 4.;
pub const MENU_INSET: f32 = 5.;
pub const CONTROL: f32 = inner(FLOATING, CONTROL_INSET);
pub const MENU_ITEM: f32 = inner(FLOATING, MENU_INSET);

pub const NOTCH_FILLET: f32 = 2.;
pub const AVATAR: f32 = 16.;
pub const BUBBLE_PADDING: f32 = 9.;

pub fn bubble(wrapped: bool) -> f32 {
    if wrapped {
        FLOATING
    } else {
        super::typography::BODY.line_height / 2. + BUBBLE_PADDING
    }
}

const fn inner(outer: f32, inset: f32) -> f32 {
    (outer - inset).max(0.)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_corners_share_a_center_until_the_inner_edge_is_square() {
        assert_eq!(CONTROL + CONTROL_INSET, FLOATING);
        assert_eq!(MENU_ITEM + MENU_INSET, FLOATING);
        assert_eq!(inner(FLOATING, FLOATING + 1.), 0.);
    }
}
