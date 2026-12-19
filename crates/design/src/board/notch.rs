//! A single bubble outline keeps the two small fillets tangent to the avatar cutout.
use super::{AVATAR_OVERLAP, BUBBLE_X};
use crate::corners::{AVATAR, NOTCH_FILLET};
use rune::{Color, El, Path, Shape, el};
use std::f32::consts::{FRAC_PI_2 as QUARTER, PI};

const CUTOUT_RADIUS: f32 = AVATAR + 3.;
const CENTER_X: f32 = BUBBLE_X + AVATAR;
const CENTER_Y: f32 = AVATAR_OVERLAP - AVATAR;

// The fillet center lies on the cutout expanded by NOTCH_FILLET and the bubble inset by NOTCH_FILLET.
// On a pill the left fillet touches the curved end instead of the flat top.
fn left_fillet(r: f32) -> (f32, f32, f32) {
    let x = CENTER_X
        - ((CUTOUT_RADIUS + NOTCH_FILLET).powi(2) - (NOTCH_FILLET - CENTER_Y).powi(2)).sqrt();
    if x >= r {
        return (x, NOTCH_FILLET, -QUARTER);
    }
    let dx = CENTER_X - r;
    let dy = CENTER_Y - r;
    let d = dx.hypot(dy);
    let angle = dy.atan2(dx)
        - ((d * d + (r - NOTCH_FILLET).powi(2) - (CUTOUT_RADIUS + NOTCH_FILLET).powi(2))
            / (2. * d * (r - NOTCH_FILLET)))
            .acos();
    (
        r + (r - NOTCH_FILLET) * angle.cos(),
        r + (r - NOTCH_FILLET) * angle.sin(),
        angle,
    )
}

// Cubic approximation of a circular arc with matching endpoint tangents.
fn arc(path: Path, x: f32, y: f32, r: f32, start: f32, end: f32) -> Path {
    let k = 4. / 3. * ((end - start) / 4.).tan();
    let (a, b) = start.sin_cos();
    let (c, d) = end.sin_cos();
    path.cubic_to(
        [x + r * (b - k * a), y + r * (a + k * b)],
        [x + r * (d + k * c), y + r * (c - k * d)],
        [x + r * d, y + r * c],
    )
}

pub(super) fn background(w: f32, h: f32, r: f32, color: Color) -> El {
    let background = el().absolute(0., 0.).w_full().h_full();
    let right = CENTER_X
        + ((CUTOUT_RADIUS + NOTCH_FILLET).powi(2) - (NOTCH_FILLET - CENTER_Y).powi(2)).sqrt();
    // In a very narrow sidebar the notch can reach the opposite corner.
    if right > w - r {
        return background.fill(color).radius(r).cutout_circle(
            [CENTER_X, CENTER_Y],
            CUTOUT_RADIUS,
            CUTOUT_RADIUS,
        );
    }
    let path = outline(w, h, r, right);
    background.shape(Shape::new().fill_path(&path, color))
}

fn outline(w: f32, h: f32, r: f32, right: f32) -> Path {
    let (left, top, angle) = left_fillet(r);
    let a = (top - CENTER_Y).atan2(left - CENTER_X);
    let b = (NOTCH_FILLET - CENTER_Y).atan2(right - CENTER_X);
    let mut path = arc(Path::new().move_to([0., r]), r, r, r, -PI, angle);
    if left > r {
        path = path.line_to([left, 0.]);
    }
    path = arc(path, left, top, NOTCH_FILLET, angle, a - PI);
    path = arc(path, CENTER_X, CENTER_Y, CUTOUT_RADIUS, a, QUARTER);
    path = arc(path, CENTER_X, CENTER_Y, CUTOUT_RADIUS, QUARTER, b);
    path = arc(path, right, NOTCH_FILLET, NOTCH_FILLET, b - PI, -QUARTER);
    path = arc(path.line_to([w - r, 0.]), w - r, r, r, -QUARTER, 0.);
    path = arc(path.line_to([w, h - r]), w - r, h - r, r, 0., QUARTER);
    arc(path.line_to([r, h]), r, h - r, r, QUARTER, PI).close()
}

/// The pin center sits at the corner itself. Two tangent fillets join
/// a circular cutout bisected by the 45° diagonal. Only the background
/// is reflected, keeping the header and actions in reading order.
pub(crate) fn corner(w: f32, h: f32, left: bool, above: bool, fill: Color, line: Color) -> El {
    let r = crate::corners::PANEL;
    let f = NOTCH_FILLET;
    let outer = CUTOUT_RADIUS + f;
    let offset = (outer * outer - f * f).sqrt();
    let theta = f.atan2(offset);
    let path = Path::new().move_to([0., offset]);
    let path = arc(path, f, offset, f, PI, PI + QUARTER - theta);
    let path = arc(path, 0., 0., CUTOUT_RADIUS, QUARTER - theta, theta);
    let path = arc(path, offset, f, f, PI + theta, PI + QUARTER);
    let path = arc(path.line_to([w - r, 0.]), w - r, r, r, -QUARTER, 0.);
    let path = arc(path.line_to([w, h - r]), w - r, h - r, r, 0., QUARTER);
    let path = arc(path.line_to([r, h]), r, h - r, r, QUARTER, PI).close();
    let shape =
        Shape::new()
            .fill_path(&path, fill)
            .stroke_path(&path, 1., rune::LineCap::Round, line);
    let sx = if left { -1. } else { 1. };
    let sy = if above { -1. } else { 1. };
    el().absolute(0., 0.)
        .size(w, h)
        .shape(shape)
        .scale_xy(sx, sy)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn left_fillet_is_tangent_to_the_notch_and_bubble() {
        for wrapped in [true, false] {
            let r = crate::corners::bubble(wrapped);
            let (x, y, _) = left_fillet(r);
            let inset = if wrapped { y } else { r - (r - x).hypot(r - y) };
            assert!((inset - NOTCH_FILLET).abs() < 0.001);
            assert!(
                ((x - CENTER_X).hypot(y - CENTER_Y) - CUTOUT_RADIUS - NOTCH_FILLET).abs() < 0.001
            );
        }
    }
}
