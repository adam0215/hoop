//! Project both axes onto the same one-dimensional problem. Keep the perpendicular
//! interval to choose neighbors in the same row and to place the measurements.
use hoop_core::Bounds;
use hoop_design::gestures::Measurement;

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct Span {
    pub start: f64,
    pub end: f64,
    pub length: f64,
    low: f64,
    high: f64,
}

impl Span {
    pub fn project(bounds: Bounds, horizontal: bool) -> Self {
        let (p, width, height) = bounds.geometry();
        let (start, length, low, thickness) = if horizontal {
            (p.x, width, p.y, height)
        } else {
            (p.y, height, p.x, width)
        };
        Self {
            start,
            end: start + length,
            length,
            low,
            high: low + thickness,
        }
    }

    fn rank(self, other: Self) -> (bool, f64, f64) {
        let separate = self.low >= other.high || self.high <= other.low;
        let gap = (self.start - other.end).max(other.start - self.end);
        let offset = (self.low - other.low + (self.high - other.high)).abs();
        (separate, gap, offset)
    }

    /// Prefer neighbors with perpendicular overlap, but allow offset
    /// frames as well. Never scan all pairs in a large scene.
    fn neighbor(self, others: impl Iterator<Item = Self>, before: bool) -> Option<Self> {
        others
            .filter(|s| {
                if before {
                    s.end <= self.start
                } else {
                    s.start >= self.end
                }
            })
            .reduce(|a, b| if self.rank(a) <= self.rank(b) { a } else { b })
    }

    fn measure(self, next: Self, origin: f64, cross: f64, scale: f64) -> Measurement {
        let low = self.low.min(next.low);
        let high = self.high.max(next.high);
        let aligned = self.low == next.low && self.high == next.high;
        Measurement {
            from: ((self.end - origin) * scale) as f32,
            to: ((next.start - origin) * scale) as f32,
            center: ((low + (high - low) * 0.5 - cross) * scale) as f32,
            band: aligned.then_some((
                ((low - cross) * scale) as f32,
                ((high - cross) * scale) as f32,
            )),
            distance: next.start - self.end,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Pair(Span, Span);

impl Pair {
    pub fn present(self, mut others: impl Iterator<Item = Span> + Clone) -> bool {
        others.clone().any(|a| a == self.0) && others.any(|b| b == self.1)
    }

    /// Extend a pair at either end or distribute the moving frame between two.
    pub fn candidates(
        moving: Span,
        others: impl Iterator<Item = Span> + Clone,
        mut offer: impl FnMut(f64, Self),
    ) {
        let before = moving.neighbor(others.clone(), true);
        let after = moving.neighbor(others.clone(), false);
        let length = moving.length;
        if let (Some(a), Some(b)) = (before, after) {
            let room = b.start - a.end - length;
            if room > 0. {
                offer(a.end + room * 0.5, Self(a, b));
            }
        }
        if let Some(b) = before
            && let Some(a) = b.neighbor(others.clone(), true)
        {
            let gap = b.start - a.end;
            if gap > 0. && after.is_none_or(|next| b.end + gap + length <= next.start) {
                offer(b.end + gap, Self(a, b));
            }
        }
        if let Some(a) = after
            && let Some(b) = a.neighbor(others, false)
        {
            let gap = b.start - a.end;
            if gap > 0. && before.is_none_or(|prev| a.start - gap - length >= prev.end) {
                offer(a.start - gap - length, Self(a, b));
            }
        }
    }

    pub fn measures(self, moving: Span, origin: f64, cross: f64, scale: f64) -> [Measurement; 2] {
        let Self(a, b) = self;
        let [first, middle, last] = if moving.start < a.start {
            [moving, a, b]
        } else if moving.start < b.start {
            [a, moving, b]
        } else {
            [a, b, moving]
        };
        [
            first.measure(middle, origin, cross, scale),
            middle.measure(last, origin, cross, scale),
        ]
    }
}
