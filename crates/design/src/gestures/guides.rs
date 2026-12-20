use super::*;
use rune::Color;

/// Coordinates are in the padded surface's logical points. The label retains
/// the actual distance in canvas units when the camera zooms.
pub struct Measurement {
    pub from: f32,
    pub to: f32,
    pub center: f32,
    pub band: Option<(f32, f32)>,
    pub distance: f64,
}

pub struct AxisGuides {
    pub edge: Option<f32>,
    pub spacing: Option<[Measurement; 2]>,
}

fn number(distance: f64) -> String {
    let value = format!("{distance:.2}");
    value.trim_end_matches('0').trim_end_matches('.').to_owned()
}

impl Measurement {
    fn draw(self, mut world: El, color: Color, horizontal: bool, key: &str) -> El {
        let Self {
            from,
            to,
            center,
            band,
            distance,
        } = self;
        if ![from, to, center].iter().all(|n| n.is_finite()) || to <= from {
            return world;
        }
        let rect = |along: f32, cross: f32, length: f32, thickness: f32| {
            if horizontal {
                el().absolute(along, cross).size(length, thickness)
            } else {
                el().absolute(cross, along).size(thickness, length)
            }
        };
        let middle = from + (to - from) * 0.5;
        let text = number(distance);
        let style = typography::TOOLBAR;
        let (width, height) = rune::text::measure(&text, &[], style, None);
        if let Some((low, high)) = band {
            // Use the shared edges directly, with no border, padding or minimum
            // size that could make the band protrude beyond either frame.
            world = world.child(
                rect(from, low, to - from, high - low)
                    .key(format!("{key}-band"))
                    .fill(color.alpha(0.17)),
            );
        } else {
            // Interrupt the rule behind the digits, leaving both end caps intact.
            let half = if horizontal {
                width * 0.5 + 4.
            } else {
                height * 0.5 + 2.
            };
            let segment = (to - from) * 0.5 - half;
            if segment > 0. {
                for start in [from, middle + half] {
                    world = world.child(rect(start, center - 0.5, segment, 1.).fill(color));
                }
            }
            for (end, position) in [("start", from), ("end", to - 1.)] {
                world = world.child(
                    rect(position, center - 5., 1., 10.)
                        .key(format!("{key}-{end}"))
                        .fill(color),
                );
            }
        }
        let (x, y) = if horizontal {
            (middle, center)
        } else {
            (center, middle)
        };
        world.child(
            el().absolute(x - width * 0.5 - 1., y - height * 0.5)
                .size(width + 2., height)
                .center()
                .key(format!("{key}-value"))
                .child(label(&text, style, color)),
        )
    }
}

impl Surface<'_> {
    #[must_use]
    pub fn guides(self, c: Chrome, [x, y]: [AxisGuides; 2], size: (f32, f32)) -> Self {
        let mut world = self.world;
        let color = accents::alignment(c.dark);
        if let Some(x) = x.edge {
            world = world.child(
                el().key("guide-x")
                    .absolute(x, 0.)
                    .size(1., size.1 + 2. * PAD)
                    .fill(color),
            );
        }
        if let Some(y) = y.edge {
            world = world.child(
                el().key("guide-y")
                    .absolute(0., y)
                    .size(size.0 + 2. * PAD, 1.)
                    .fill(color),
            );
        }
        for (axis, measurements) in [("x", x.spacing), ("y", y.spacing)] {
            if let Some(pair) = measurements {
                for (i, gap) in pair.into_iter().enumerate() {
                    world = gap.draw(world, color, axis == "x", &format!("gap-{axis}-{i}"));
                }
            }
        }
        Self { world, ..self }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn spacing_labels_have_no_units_or_spurious_zeroes() {
        assert_eq!(number(64.), "64");
        assert_eq!(number(120.), "120");
        assert_eq!(number(32.5), "32.5");
    }
}
