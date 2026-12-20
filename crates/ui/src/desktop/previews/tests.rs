use super::*;
use hoop_core::{ProjectId, ScreenPoint};

#[test]
fn overview_warms_the_middle_of_a_512_frame_grid_first() -> Result<(), &'static str> {
    use hoop_core::{Bounds, CanvasPoint, Command};
    let mut project = Project::new(ProjectId(1));
    for n in 0..512 {
        let origin = CanvasPoint {
            x: f64::from(n % 32) * 100.,
            y: f64::from(n / 32) * 100.,
        };
        let bounds = Bounds::new(origin, 80., 80.).map_err(|_| "bounds")?;
        project
            .execute(Command::Create { bounds, name: None })
            .map_err(|_| "frame")?;
    }
    let camera = Camera::new(CanvasPoint { x: 0., y: 0. }, 0.25).map_err(|_| "camera")?;
    let (first, count) = visible_previews(&project, camera, (820., 420.))
        .next()
        .ok_or("preview")?;
    assert_eq!(count, 512);
    assert_eq!(first.number, 8 * 32 + 16);
    Ok(())
}

#[test]
fn restore_prioritizes_coverage_at_saved_pan_and_zoom() -> Result<(), &'static str> {
    use hoop_core::{Bounds, CanvasPoint, Command};
    let mut project = Project::new(ProjectId(1));
    let camera = Camera::new(CanvasPoint { x: 1000., y: 100. }, 2.).map_err(|_| "camera")?;
    for x in [0., 960., 1030., 1090., 1110.] {
        let bounds = Bounds::new(CanvasPoint { x, y: 100. }, 50., 50.).map_err(|_| "bounds")?;
        project
            .execute(Command::Create { bounds, name: None })
            .map_err(|_| "frame")?;
    }
    // Only ten units of frames 1 and 3 are visible. Frame 4 counts
    // towards the pixel budget but lies entirely in the overscan.
    let visible: alloc::vec::Vec<_> = visible_previews(&project, camera, (200., 100.))
        .map(|(id, n)| (id.number, n))
        .collect();
    assert_eq!(visible, [(2, 4), (3, 4), (1, 4)]);
    assert_eq!(visible_previews(&project, camera, (0., 0.)).count(), 0);
    Ok(())
}

#[test]
fn dense_overview_prioritizes_selected_and_on_screen_frames() {
    let id = |number| FrameId {
        project: ProjectId(1),
        number,
    };
    let mut visible = alloc::vec![];
    for number in 0..(Previews::MAX_ENTRIES as u64 + 2) {
        let origin = ScreenPoint {
            x: if number == 1 { PAD.into() } else { 0. },
            y: PAD.into(),
        };
        visible.push((
            id(number),
            ScreenRect {
                origin,
                width: 40.,
                height: 40.,
            },
        ));
    }
    let choose = |visible: &[(FrameId, ScreenRect)]| {
        let focus = Focus::new(Camera::default(), Camera::default(), (800., 600.));
        let mut demand = Demand::default();
        demand.ranked.extend(
            visible
                .iter()
                .map(|&(i, r)| focus.priority(i, r, Some(id(0)))),
        );
        demand.rank();
        demand.ranked.into_iter().map(|p| p.id).collect::<Vec<_>>()
    };
    let chosen = choose(&visible);
    assert_eq!(chosen.len(), Previews::MAX_ENTRIES);
    assert_eq!(&chosen[..2], &[id(1), id(0)]);
    assert!(!chosen.contains(&id(2)));

    for (_, rect) in &mut visible {
        rect.origin.x = PAD.into();
    }
    visible[1].1.width = 400.;
    let chosen = choose(&visible);
    assert!(chosen.contains(&id(0)) && chosen.contains(&id(1)));
    assert!(!chosen.contains(&id(2)));
}
