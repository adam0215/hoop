use super::*;

// Check the names computed by Rune, including dynamic project and frame names,
// after composing the whole tree. An icon's internal key is not a label.
fn assert_named_controls(rt: &Runtime<Desktop>) {
    let mut count = 0;
    for element in rt.elements() {
        if element.exiting
            || element.inert
            || !matches!(
                element.role,
                "button" | "tab" | "menuitem" | "menuitemradio"
            )
        {
            continue;
        }
        count += 1;
        assert!(
            element
                .accessible_name
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty()),
            "unnamed {} at {} ({:?}) on {:?}",
            element.role,
            element.path,
            element.key,
            rt.state.route()
        );
    }
    assert!(count > 0, "missing controls on {:?}", rt.state.route());
}

#[test]
fn interactive_controls_keep_accessible_names_through_navigation() {
    let mut rt = Runtime::new(
        sample(false),
        |s, cx| s.view(cx).into(),
        (960., 740.),
        Env::new(true, 1.),
    );
    rt.frame(0.);
    assert_named_controls(&rt);
    for key in [
        "sort",
        "name",
        "settings",
        "light",
        "back",
        "project-1",
        "comments",
        "history",
        "close-history",
        "frame-1-0-more",
    ] {
        click(&mut rt, key);
        assert_named_controls(&rt);
    }
}
