//! Axis locks are independent and thresholds are measured in screen points.
use hoop_core::{Bounds, Camera, CanvasPoint, Frame, FrameId, ScreenPoint};

const ENGAGE: f64 = 6.;
const RELEASE: f64 = 12.;

mod spacing;
use hoop_design::gestures::AxisGuides;
use spacing::{Pair, Span};

#[derive(Clone, Copy, Default)]
struct Lock {
    origin: f64,
    edge: Option<f64>,
    pair: Option<Pair>,
}

fn snap(
    last: Option<Lock>,
    moving: Span,
    scale: f64,
    others: impl Iterator<Item = Span> + Clone,
    exact: bool,
) -> Option<Lock> {
    let mut best: Option<Lock> = None;
    let distance = |target: f64| (target - moving.start).abs() * scale;
    let retained = |target: f64| last.is_some_and(|l| l.origin == target);
    let mut offer = |candidate: Lock| {
        let target = candidate.origin;
        let limit = if exact {
            0.
        } else if retained(target) {
            RELEASE
        } else {
            ENGAGE
        };
        if !target.is_finite() || distance(target) > limit {
            return;
        }
        if let Some(current) = &mut best {
            if current.origin == target {
                // A different row may also have an edge at this spacing.
                current.edge = current.edge.or(candidate.edge);
                current.pair = current.pair.or(candidate.pair);
                return;
            }
            if retained(current.origin)
                || (!retained(target) && distance(current.origin) <= distance(target))
            {
                return;
            }
        }
        best = Some(candidate);
    };
    for other in others.clone() {
        for edge in [other.start, other.end] {
            for offset in [0., moving.end - moving.start] {
                offer(Lock {
                    origin: edge - offset,
                    edge: Some(edge),
                    pair: None,
                });
            }
        }
    }
    Pair::candidates(moving, others, |origin, pair| {
        offer(Lock {
            origin,
            edge: None,
            pair: Some(pair),
        })
    });
    best
}

pub(super) struct Placement {
    pub id: FrameId,
    pub start: Bounds,
    pub current: Bounds,
    horizontal: Option<Lock>,
    vertical: Option<Lock>,
}

impl Placement {
    pub fn new(id: FrameId, start: Bounds) -> Self {
        Self {
            id,
            start,
            current: start,
            horizontal: None,
            vertical: None,
        }
    }

    pub fn drag(&mut self, frames: &[Frame], scale: f64, dx: f64, dy: f64) -> CanvasPoint {
        let (origin, _, _) = self.start.geometry();
        let x = origin.x + dx / scale;
        let y = origin.y + dy / scale;
        let origin = CanvasPoint { x, y };
        let Ok(raw) = self.start.moved(origin) else {
            return self.start.geometry().0;
        };
        self.match_guides(frames, raw, scale, false);
        CanvasPoint {
            x: self.horizontal.map_or(x, |l| l.origin),
            y: self.vertical.map_or(y, |l| l.origin),
        }
    }

    fn match_guides(&mut self, frames: &[Frame], raw: Bounds, scale: f64, exact: bool) {
        let others = frames.iter().filter(|f| f.id != self.id);
        let find = |last, horizontal| {
            snap(
                last,
                Span::project(raw, horizontal),
                scale,
                others.clone().map(|f| Span::project(f.bounds, horizontal)),
                exact,
            )
        };
        self.horizontal = find(self.horizontal, true);
        self.vertical = find(self.vertical, false);
    }

    pub fn at_rest(frame: &Frame, frames: &[Frame]) -> Self {
        let mut placement = Self::new(frame.id, frame.bounds);
        placement.match_guides(frames, frame.bounds, 1., true);
        placement
    }

    pub fn guides(&self, camera: Camera) -> [AxisGuides; 2] {
        let p = camera.origin();
        let scale = camera.scale();
        let project = |lock: Option<Lock>, horizontal: bool| {
            let (origin, cross) = if horizontal { (p.x, p.y) } else { (p.y, p.x) };
            let moving = Span::project(self.current, horizontal);
            AxisGuides {
                edge: lock
                    .and_then(|l| l.edge)
                    .map(|edge| ((edge - origin) * scale) as f32),
                spacing: lock
                    .and_then(|l| l.pair)
                    .map(|pair| pair.measures(moving, origin, cross, scale)),
            }
        };
        [
            project(self.horizontal, true),
            project(self.vertical, false),
        ]
    }
}

/// Interpolate the canvas point at the viewport center. Doing this with the
/// camera origin would cause the target to drift sideways during the zoom.
pub(super) struct Flight {
    start: Option<f64>,
    from: Camera,
    center: ScreenPoint,
    target: CanvasPoint,
    scale: f64,
}

impl Flight {
    pub fn new(from: Camera, bounds: Bounds, size: (f32, f32)) -> Self {
        let (origin, w, h) = bounds.geometry();
        let (width, height) = (f64::from(size.0), f64::from(size.1));
        let scale = ((width - 96.) / w)
            .min((height - 176.) / h)
            .clamp(0.0625, 16.);
        let center = ScreenPoint {
            x: width / 2.,
            y: height / 2. + 24.,
        };
        let target = CanvasPoint {
            x: origin.x + w / 2.,
            y: origin.y + h / 2.,
        };
        Self {
            start: None,
            from,
            center,
            target,
            scale,
        }
    }

    pub fn at(&mut self, now: f64) -> (Camera, bool) {
        let start = *self.start.get_or_insert(now);
        let t = ((now - start) / 0.31).clamp(0., 1.);
        let progress = t * t * (3. - 2. * t);
        let lerp = |a: f64, b: f64| a * (1. - progress) + b * progress;
        let focus = self.from.to_canvas(self.center);
        let scale = lerp(self.from.scale(), self.scale);
        let origin = CanvasPoint {
            x: lerp(focus.x, self.target.x) - self.center.x / scale,
            y: lerp(focus.y, self.target.y) - self.center.y / scale,
        };
        (Camera::new(origin, scale).unwrap_or(self.from), t >= 1.)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hoop_core::{InvalidGeometry, ProjectId};

    #[test]
    fn drag_latches_both_edges_and_releases_independently() -> Result<(), InvalidGeometry> {
        let id = FrameId {
            project: ProjectId(1),
            number: 0,
        };
        let moving = Frame {
            id,
            bounds: Bounds::new(CanvasPoint { x: 0., y: 0. }, 80., 60.)?,
        };
        let fixed = Frame {
            id: FrameId { number: 1, ..id },
            bounds: Bounds::new(CanvasPoint { x: 200., y: 200. }, 100., 100.)?,
        };
        let frames = [moving, fixed];
        let mut placement = Placement::new(id, moving.bounds);
        assert_eq!(
            placement.drag(&frames, 2., 4., 4.),
            CanvasPoint { x: 2., y: 2. }
        );
        assert_eq!(
            placement.drag(&frames, 2., 245., 395.),
            CanvasPoint { x: 120., y: 200. }
        );
        assert_eq!(
            placement.drag(&frames, 2., 250., 413.),
            CanvasPoint { x: 120., y: 206.5 }
        );
        assert_eq!(
            placement.drag(&frames, 2., 253., 420.),
            CanvasPoint { x: 126.5, y: 210. }
        );
        Ok(())
    }

    #[test]
    fn flight_centers_target_with_header_clearance() -> Result<(), InvalidGeometry> {
        let bounds = Bounds::new(CanvasPoint { x: 900., y: -250. }, 400., 200.)?;
        let mut flight = Flight::new(Camera::default(), bounds, (896., 700.));
        assert_eq!(flight.at(5.), (Camera::default(), false));
        let (camera, done) = flight.at(5.4);
        assert!(done);
        assert_eq!(camera.scale(), 2.);
        assert_eq!(
            camera.to_screen(CanvasPoint { x: 1100., y: -150. }),
            ScreenPoint { x: 448., y: 374. }
        );
        Ok(())
    }
}
