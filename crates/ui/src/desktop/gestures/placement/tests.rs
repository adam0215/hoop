use super::*;
use hoop_core::{InvalidGeometry, ProjectId};

fn frame(number: u64, x: f64, y: f64, w: f64, h: f64) -> Result<Frame, InvalidGeometry> {
    Ok(Frame {
        id: FrameId {
            project: ProjectId(1),
            number,
        },
        bounds: Bounds::new(CanvasPoint { x, y }, w, h)?,
    })
}

#[test]
fn matching_gaps_work_at_either_end_and_between_unequal_widths() -> Result<(), InvalidGeometry> {
    let frames = [
        frame(0, 0., 50., 100., 60.)?,
        frame(1, 164., 50., 80., 60.)?,
        frame(2, 308., 50., 100., 60.)?,
    ];
    for moving in frames {
        let mut placement = Placement::new(moving.id, moving.bounds);
        let point = placement.drag(&frames, 1., 4., 2.);
        assert_eq!(point, moving.bounds.geometry().0);
        placement.current = moving.bounds.moved(point)?;
        let [x, y] = placement.guides(Camera::default());
        let [a, b] = x.spacing.ok_or(InvalidGeometry)?;
        assert_eq!((a.from, a.to, b.from, b.to), (100., 164., 244., 308.));
        for gap in [a, b] {
            assert_eq!(gap.distance, 64.);
            assert_eq!(gap.band, Some((50., 110.)));
            assert_eq!(gap.center, 80.);
        }
        assert_eq!(y.edge, Some(50.));
    }
    Ok(())
}

#[test]
fn vertical_rulers_center_on_combined_bounds_and_preserve_units() -> Result<(), InvalidGeometry> {
    let frames = [
        frame(0, 50., 0., 60., 100.)?,
        frame(1, 90., 164., 60., 80.)?,
        frame(2, 90., 308., 100., 100.)?,
    ];
    let moving = frames[2];
    let mut placement = Placement::new(moving.id, moving.bounds);
    let point = placement.drag(&frames, 2., 0., -5.);
    assert_eq!(point.y, 308.);
    let [_, y] = placement.guides(Camera::new(CanvasPoint { x: 10., y: 0. }, 2.)?);
    let [a, b] = y.spacing.ok_or(InvalidGeometry)?;
    assert_eq!((a.center, b.center), (180., 260.));
    assert_eq!((a.band, b.band), (None, None));
    assert_eq!((a.distance, b.distance), (64., 64.));
    assert_eq!((a.from, a.to, b.from, b.to), (200., 328., 488., 616.));
    Ok(())
}

#[test]
fn narrow_gaps_stay_locked_across_overlap_until_release() -> Result<(), InvalidGeometry> {
    let frames = [
        frame(0, 0., 0., 100., 100.)?,
        frame(1, 108., 108., 100., 100.)?,
        frame(2, 216., 216., 100., 100.)?,
    ];
    let moving = frames[2];
    let mut placement = Placement::new(moving.id, moving.bounds);
    for delta in [1., -9., -12.] {
        assert_eq!(
            placement.drag(&frames, 1., delta, delta),
            CanvasPoint { x: 216., y: 216. }
        );
    }
    assert_eq!(
        placement.drag(&frames, 1., -13., -13.),
        CanvasPoint { x: 208., y: 208. }
    );
    Ok(())
}

#[test]
fn fractional_zoom_does_not_change_the_length_or_release_an_edge() -> Result<(), InvalidGeometry> {
    let moving = frame(0, 100., 0., 100., 100.)?;
    let frames = [moving, frame(1, 200., 0., 100., 100.)?];
    let mut placement = Placement::new(moving.id, moving.bounds);
    for delta in [3., 7., 12.] {
        assert_eq!(placement.drag(&frames, 1.5, delta, 0.).x, 100.);
    }
    assert!(placement.drag(&frames, 1.5, 13., 0.).x > 108.);
    Ok(())
}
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
        ScreenPoint { x: 448., y: 392. }
    );
    Ok(())
}
