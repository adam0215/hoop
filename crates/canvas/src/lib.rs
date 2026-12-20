//! Coordinates in screen points, canvas units and frame-local pixels.
#![no_std]
#![forbid(clippy::indexing_slicing)]

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CanvasPoint {
    pub x: f64,
    pub y: f64,
}

/// Pixel coordinates relative to the frame's top-left corner.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FramePoint {
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScreenPoint {
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bounds {
    origin: CanvasPoint,
    width: f64,
    height: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScreenRect {
    pub origin: ScreenPoint,
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct InvalidGeometry;

impl Bounds {
    pub fn new(origin: CanvasPoint, width: f64, height: f64) -> Result<Self, InvalidGeometry> {
        let right = origin.x + width;
        let bottom = origin.y + height;
        if right.is_finite() && bottom.is_finite() && right > origin.x && bottom > origin.y {
            Ok(Self {
                origin,
                width,
                height,
            })
        } else {
            Err(InvalidGeometry)
        }
    }

    pub fn geometry(self) -> (CanvasPoint, f64, f64) {
        (self.origin, self.width, self.height)
    }

    #[must_use]
    pub fn to_canvas(self, point: FramePoint) -> CanvasPoint {
        CanvasPoint {
            x: self.origin.x + point.x,
            y: self.origin.y + point.y,
        }
    }

    /// Dragging beyond the frame clips the annotation at the nearest edge.
    #[must_use]
    pub fn to_frame_clamped(self, point: CanvasPoint) -> FramePoint {
        FramePoint {
            x: (point.x - self.origin.x).clamp(0., self.width),
            y: (point.y - self.origin.y).clamp(0., self.height),
        }
    }

    pub fn contains_annotation(self, point: FramePoint, area: Option<(f64, f64)>) -> bool {
        point.x >= 0.
            && point.y >= 0.
            && point.x <= self.width
            && point.y <= self.height
            && area.is_none_or(|(w, h)| {
                w > 0. && h > 0. && point.x + w <= self.width && point.y + h <= self.height
            })
    }

    /// Keep a frame-local annotation at the same relative position after a resize.
    /// Clamp rounding at the far edges so an area can still end flush with them.
    #[must_use]
    pub fn project_annotation(
        self,
        point: FramePoint,
        area: Option<(f64, f64)>,
        target: Self,
    ) -> (FramePoint, Option<(f64, f64)>) {
        let (sx, sy) = (target.width / self.width, target.height / self.height);
        let point = FramePoint {
            x: (point.x * sx).min(target.width),
            y: (point.y * sy).min(target.height),
        };
        let area = area.map(|(w, h)| {
            (
                (w * sx).min(target.width - point.x),
                (h * sy).min(target.height - point.y),
            )
        });
        (point, area)
    }

    pub fn moved(self, origin: CanvasPoint) -> Result<Self, InvalidGeometry> {
        Self::new(origin, self.width, self.height)
    }

    /// Half-open edges give adjacent frames a single hit.
    /// ```compile_fail
    /// use hoop_canvas::{Bounds, ScreenPoint};
    /// fn wrong(bounds: Bounds, p: ScreenPoint) { bounds.contains(p); }
    /// ```
    #[must_use]
    pub fn contains(self, point: CanvasPoint) -> bool {
        self.origin.x <= point.x
            && point.x < self.origin.x + self.width
            && self.origin.y <= point.y
            && point.y < self.origin.y + self.height
    }

    #[must_use]
    pub fn intersects(self, other: Self) -> bool {
        self.origin.x < other.origin.x + other.width
            && other.origin.x < self.origin.x + self.width
            && self.origin.y < other.origin.y + other.height
            && other.origin.y < self.origin.y + self.height
    }
}

/// Origin is the canvas point at the top left of the window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera {
    origin: CanvasPoint,
    zoom: f64,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            origin: CanvasPoint { x: 0., y: 0. },
            zoom: 1.,
        }
    }
}

impl Camera {
    pub const MIN_ZOOM: f64 = 0.0625;
    pub const MAX_ZOOM: f64 = 16.;

    pub fn origin(self) -> CanvasPoint {
        self.origin
    }
    pub fn scale(self) -> f64 {
        self.zoom
    }

    /// Drag deltas are in screen points. Keep the world origin in double precision.
    #[must_use]
    pub fn pan(self, dx: f64, dy: f64) -> Self {
        let origin = self.to_canvas(ScreenPoint { x: -dx, y: -dy });
        Self::new(origin, self.zoom).unwrap_or(self)
    }

    #[must_use]
    pub fn zoom_at(self, focus: ScreenPoint, factor: f64) -> Self {
        let p = self.to_canvas(focus);
        let zoom = (self.zoom * factor).clamp(Self::MIN_ZOOM, Self::MAX_ZOOM);
        Self::new(
            CanvasPoint {
                x: p.x - focus.x / zoom,
                y: p.y - focus.y / zoom,
            },
            zoom,
        )
        .unwrap_or(self)
    }

    pub fn new(origin: CanvasPoint, zoom: f64) -> Result<Self, InvalidGeometry> {
        if zoom.is_finite() && zoom > 0. && origin.x.is_finite() && origin.y.is_finite() {
            Ok(Self { origin, zoom })
        } else {
            Err(InvalidGeometry)
        }
    }

    #[must_use]
    pub fn to_canvas(self, p: ScreenPoint) -> CanvasPoint {
        CanvasPoint {
            x: self.origin.x + p.x / self.zoom,
            y: self.origin.y + p.y / self.zoom,
        }
    }

    #[must_use]
    pub fn to_screen(self, p: CanvasPoint) -> ScreenPoint {
        ScreenPoint {
            x: (p.x - self.origin.x) * self.zoom,
            y: (p.y - self.origin.y) * self.zoom,
        }
    }

    pub fn viewport(self, width: f64, height: f64) -> Result<Viewport, InvalidGeometry> {
        Ok(Viewport {
            camera: self,
            area: Bounds::new(self.origin, width / self.zoom, height / self.zoom)?,
        })
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Viewport {
    camera: Camera,
    area: Bounds,
}

impl Viewport {
    /// Cull before transforming. Partially visible frames retain their original size.
    #[must_use]
    pub fn project(self, bounds: Bounds) -> Option<ScreenRect> {
        self.area.intersects(bounds).then(|| ScreenRect {
            origin: self.camera.to_screen(bounds.origin),
            width: bounds.width * self.camera.zoom,
            height: bounds.height * self.camera.zoom,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_coordinates_follow_the_frame_and_clip_at_its_edges() -> Result<(), InvalidGeometry> {
        let bounds = Bounds::new(CanvasPoint { x: -40., y: 120. }, 100., 80.)?;
        let point = FramePoint { x: 25., y: 10. };
        assert_eq!(bounds.to_frame_clamped(bounds.to_canvas(point)), point);

        let moved = bounds.moved(CanvasPoint { x: 4., y: -3. })?;
        assert_eq!(moved.to_canvas(point), CanvasPoint { x: 29., y: 7. });
        assert_eq!(
            moved.to_frame_clamped(CanvasPoint { x: -2., y: 99. }),
            FramePoint { x: 0., y: 80. }
        );
        Ok(())
    }

    #[test]
    fn edges_and_clipping() -> Result<(), InvalidGeometry> {
        let zero = CanvasPoint { x: 0., y: 0. };
        let left = Bounds::new(CanvasPoint { x: -10., y: 0. }, 10., 10.)?;
        let right = left.moved(zero)?;
        assert!(!left.contains(zero));
        assert!(right.contains(zero));
        let viewport = Camera::new(zero, 2.)?.viewport(20., 20.)?;
        assert!(viewport.project(left).is_none());
        assert_eq!(
            viewport
                .project(left.moved(CanvasPoint { x: -1., y: 0. })?)
                .map(|r| r.origin.x),
            Some(-2.)
        );
        Ok(())
    }

    #[test]
    fn pan_and_zoom_round_trip() -> Result<(), InvalidGeometry> {
        let origin = CanvasPoint { x: -100., y: 20. };
        let p = ScreenPoint { x: 20., y: 30. };
        for zoom in [0.25, 1., 2., 8.] {
            let camera = Camera::new(origin, zoom)?;
            assert_eq!(camera.to_screen(camera.to_canvas(p)), p);
        }
        for bad in [0., -1., f64::INFINITY, f64::NAN] {
            assert!(Camera::new(origin, bad).is_err());
            assert!(Bounds::new(origin, bad, 10.).is_err());
        }
        Ok(())
    }
}
