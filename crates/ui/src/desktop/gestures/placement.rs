//! Axis locks are independent and thresholds are measured in screen points.
use hoop_core::{Bounds, Camera, CanvasPoint, Frame, FrameId, ScreenPoint};

const ENGAGE: f64 = 6.;
const RELEASE: f64 = 12.;

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Lock {
    edge: f64,
    offset: f64,
}

impl Lock {
    fn origin(self) -> f64 {
        self.edge - self.offset
    }
}

fn snap(
    last: Option<Lock>,
    raw: f64,
    span: f64,
    scale: f64,
    edges: impl Iterator<Item = f64>,
) -> Option<Lock> {
    let distance = |lock: Lock| (raw - lock.origin()).abs() * scale;
    let mut best = None;
    for edge in edges {
        for offset in [0., span] {
            let lock = Lock { edge, offset };
            if Some(lock) == last && distance(lock) <= RELEASE {
                return Some(lock);
            }
            if distance(lock) <= ENGAGE && best.is_none_or(|b| distance(lock) < distance(b)) {
                best = Some(lock);
            }
        }
    }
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
        let (origin, w, h) = self.start.geometry();
        let x = origin.x + dx / scale;
        let y = origin.y + dy / scale;
        let others = frames
            .iter()
            .filter(|f| f.id != self.id)
            .map(|f| f.bounds.geometry());
        self.horizontal = snap(
            self.horizontal,
            x,
            w,
            scale,
            others.clone().flat_map(|(p, w, _)| [p.x, p.x + w]),
        );
        self.vertical = snap(
            self.vertical,
            y,
            h,
            scale,
            others.flat_map(|(p, _, h)| [p.y, p.y + h]),
        );
        CanvasPoint {
            x: self.horizontal.map_or(x, Lock::origin),
            y: self.vertical.map_or(y, Lock::origin),
        }
    }

    pub fn guides(&self, camera: Camera) -> (Option<f32>, Option<f32>) {
        let origin = camera.origin();
        (
            self.horizontal
                .map(|l| ((l.edge - origin.x) * camera.scale()) as f32),
            self.vertical
                .map(|l| ((l.edge - origin.y) * camera.scale()) as f32),
        )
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
