use super::*;
use hoop_canvas::ScreenPoint;
#[test]
fn fits_left_or_below_then_clamps_to_the_available_canvas() {
    let place_at = |x, y, w| {
        place(
            ScreenRect {
                origin: ScreenPoint { x, y },
                width: 40.,
                height: 20.,
            },
            (w, 500.),
            (262., 64.),
            10.,
        )
    };
    assert_eq!(place_at(100., 2., 580.).1, HEADER);
    assert_eq!(place_at(500., 430., 580.), (228., 426.));
    assert_eq!(place_at(120., 130., 420.), (120., 160.));
    assert_eq!(place_at(120., 450., 420.), (120., 376.));
}
#[test]
fn cursor_is_native_and_has_distinct_enabled_and_disabled_states() {
    for dark in [true, false] {
        assert!(matches!(cursor(dark, true), Cursor::Image(_)));
        assert_ne!(cursor(dark, true), cursor(dark, false));
    }
}
