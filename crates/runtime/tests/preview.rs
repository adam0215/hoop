use hoop_runtime::Renderer;
use serde_json::json;
use std::sync::Arc;

const BODY: &str = r#"type Swatch = {color: string};
const swatch: Swatch = {color:'red'};
export default function App(){return <div className="h-screen" style={{background:swatch.color}}/>}"#;

#[test]
fn caches_across_clients_and_invalidates_on_edits_and_resize() -> Result<(), String> {
    let r = Renderer::default();
    let red = r.render(BODY, 40, 30)?;
    assert_eq!(&red.rgba[..4], &[255, 0, 0, 255]);
    assert!(Arc::ptr_eq(
        &red,
        &Renderer::default().render(BODY, 40, 30)?
    ));
    assert_eq!(r.render_at(BODY, 40, 30, (20, 15))?.rgba.len(), 20 * 15 * 4);
    assert_eq!(
        &r.render(&BODY.replace("red", "blue"), 40, 30)?.rgba[..4],
        &[0, 0, 255, 255]
    );
    Ok(())
}

#[test]
fn tsx_interaction_and_scroll_are_real_browser_events() -> Result<(), String> {
    let r = Renderer::default();
    let mut doc = json!({"entry":"frames/0.tsx","files":{"frames/0.tsx":r#"import {useState} from 'react'
export default function Frame(){const [on,toggle]=useState(false);return <><button className="w-full h-screen" style={{background:on?'lime':'red'}} onClick={()=>toggle(!on)}/><div className="h-screen bg-blue-500"/></>}"#},"session":"test"});
    let shot = |v: &serde_json::Value| r.web(v.clone(), 100, 100, (100, 100));
    assert_eq!(&shot(&doc)?.rgba[..4], &[255, 0, 0, 255]);
    doc["event"] = json!({"type":"click","x":20,"y":20});
    assert_eq!(&shot(&doc)?.rgba[..4], &[0, 255, 0, 255]);
    doc["event"] = json!({"type":"scroll","x":20,"y":20,"dx":0,"dy":110});
    let _ = shot(&doc)?;
    doc["event"] = json!({"type":"tick"});
    let scrolled = shot(&doc)?;
    for pixel in [0, 99 * 100 * 4] {
        let rgb = &scrolled.rgba[pixel..pixel + 3];
        assert!(
            rgb[2] > 150 && rgb[0] < 100,
            "expected blue at {pixel}, saw {rgb:?}"
        );
    }
    doc["event"] = json!([]);
    assert!(r.live_pixels(doc.clone(), 100, 100)?.is_some());
    assert!(r.live_pixels(doc, 100, 100)?.is_none());
    Ok(())
}

#[test]
fn rejects_bad_inputs_and_recovers() -> Result<(), String> {
    let r = Renderer::default();
    for source in [
        "const = ;",
        "return '<svg/>'",
        "import fs from 'node:fs';export default ()=>fs",
        "export default function App(){throw Error('test')}",
    ] {
        assert!(r.render(source, 8, 8).is_err(), "{source}")
    }
    assert!(r.render("", 0, 1).is_err());
    assert!(r.render("", 8192, 8192).is_err());
    assert!(r.render(&" ".repeat(65537), 2, 2).is_err());
    assert_eq!(r.render("", 1, 1)?.rgba, [255; 4]);
    Ok(())
}
