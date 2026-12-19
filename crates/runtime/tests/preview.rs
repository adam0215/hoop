use hoop_runtime::Renderer;
use std::sync::Arc;

const BODY: &str = r#"
    type Swatch = { color: string };
    const style: Swatch = {color: 'red'};
    return `<svg xmlns="http://www.w3.org/2000/svg" width="${width}" height="${height}">
        <rect width="${width}" height="${height}" fill="${style.color}"/>
    </svg>`;
"#;

#[test]
fn caches_across_clients_and_invalidates_on_edits_and_resize() -> Result<(), String> {
    let worker = Renderer::default();
    let first = worker.render(BODY, 40, 30)?;
    assert_eq!(&first.rgba[0..4], &[255, 0, 0, 255]);
    assert!(first.png.starts_with(b"\x89PNG\r\n\x1a\n"));
    let other = Renderer::default();
    let again = other.render(BODY, 40, 30)?;
    assert!(Arc::ptr_eq(&first, &again));
    let resized = worker.render(BODY, 20, 20)?;
    assert_eq!(resized.rgba.len(), 20 * 20 * 4);
    let blue = worker.render(&BODY.replace("red", "blue"), 40, 30)?;
    assert_eq!(&blue.rgba[0..4], &[0, 0, 255, 255]);
    Ok(())
}

#[test]
fn globals_and_jobs_are_isolated_and_host_capabilities_absent() -> Result<(), String> {
    let worker = Renderer::default();
    let svg = r#"return '<svg xmlns="http://www.w3.org/2000/svg"/>';"#;
    worker.render(
        &format!("globalThis.a = 1; Promise.resolve().then(()=>{{while(true){{}}}}); {svg}"),
        4,
        4,
    )?;
    worker.render(&format!(
        "if (['a','process','fetch','Bun','require','Deno','document','std','os'].some(key => key in globalThis)) throw Error(); {svg}"
    ),4,4)?;
    Ok(())
}

#[test]
fn rejects_bad_inputs_and_recovers_after_interrupt() -> Result<(), String> {
    let worker = Renderer::default();
    for invalid in [
        "const = ;",
        "throw Error('test')",
        "return 4",
        "return '<svg/>'",
        r#"return '<svg xmlns="http://www.w3.org/2000/svg"><image href="/file"/></svg>'"#,
        "return 'x'.repeat(1024*1024+1)",
        r#"return '<svg xmlns="http://www.w3.org/2000/svg"><rect width="8" height="8" style="filter:blur(3px)"/></svg>'"#,
        r#"new ArrayBuffer(64*1024*1024); return '<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"/>'"#,
    ] {
        assert!(worker.render(invalid, 8, 8).is_err(), "{invalid}");
    }
    assert!(worker.render("", 0, 1).is_err());
    assert!(worker.render("", 8192, 8192).is_err());
    assert!(worker.render(&" ".repeat(65537), 2, 2).is_err());
    assert!(matches!(worker.render("while (true) {}",3,3), Err(err) if err.contains("timed out")));
    assert_eq!(worker.render("", 1, 1)?.rgba, [255; 4]);
    Ok(())
}

#[test]
fn renders_text_with_default_family() -> Result<(), String> {
    let source = r#"return '<svg xmlns="http://www.w3.org/2000/svg" width="128" height="40"><text y="20">Hoop</text></svg>';"#;
    let preview = Renderer::default().render(source, 128, 40)?;
    assert!(preview.rgba.as_chunks::<4>().0.iter().any(|p| p[3] != 0));
    Ok(())
}

#[test]
fn twenty_five_variants_share_the_worker_and_reuse_all_previews() -> Result<(), String> {
    let worker = Renderer::default();
    let mut batch = Vec::new();
    for index in 0..25 {
        let source = BODY.replace("red", &format!("rgb({index}, 0, 0)"));
        let preview = worker.render(&source, 64, 64)?;
        assert_eq!(&preview.rgba[0..4], &[index, 0, 0, 255]);
        batch.push((source, preview));
    }
    for (source, preview) in batch {
        let hit = Renderer::default().render(&source, 64, 64)?;
        assert!(Arc::ptr_eq(&hit, &preview));
    }
    Ok(())
}

#[test]
fn thumbnails_keep_design_coordinates_and_do_not_replace_full_res_exports() -> Result<(), String> {
    let worker = Renderer::default();
    let source = r#"
        if (width !== 128 || height !== 64) throw Error();
        return '<svg xmlns="http://www.w3.org/2000/svg" width="100%" height="100%"><rect x="64" width="64" height="64" fill="red"/></svg>';
    "#;
    let original = worker.render(source, 128, 64)?;
    let small = worker.render_at(source, 128, 64, (4, 2))?;
    assert_eq!(small.rgba.len(), 32);
    assert_eq!(&small.rgba[..8], &[0; 8]);
    assert_eq!(&small.rgba[8..12], &[255, 0, 0, 255]);
    assert!(Arc::ptr_eq(&original, &worker.render(source, 128, 64)?));
    assert!(Arc::ptr_eq(
        &small,
        &worker.render_at(source, 128, 64, (4, 2))?
    ));
    assert!(worker.render_at(source, 64, 32, (4, 2)).is_err());
    assert!(worker.render_at(source, 128, 64, (0, 2)).is_err());
    assert!(worker.render_at(source, 128, 64, (128, 65)).is_err());
    Ok(())
}
