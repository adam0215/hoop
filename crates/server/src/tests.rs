use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use hoop_core::library::Provider;
use std::{
    cell::RefCell,
    io::{Read, Write},
    net::TcpStream,
};

fn details(name: String) -> Details {
    Details {
        name,
        created: 123,
        date: String::new(),
        thread: None,
    }
}

#[test]
fn review_from_creation_to_resolution() -> Result<(), String> {
    let state = RefCell::new(Library::default());
    let saved = RefCell::new(Vec::new());
    let apply = |r: Request| {
        r.apply(
            &mut state.borrow_mut(),
            |change| saved.borrow_mut().push(change),
            details,
        )
        .finish(|_| Ok(()));
    };
    let renderer = Renderer::default();
    let invoke =
        |name: &str, args: Value| call(json!({"name":name,"arguments":args}), &apply, &renderer);

    invoke("register_user", json!({"name":"Ari Lee"}))?;
    let created = invoke("create_project", json!({"name":"Paper"}))?;
    assert_eq!(created["structuredContent"]["project"], 1);
    let source = r#"export default function App(){return <div className="h-screen bg-[red]" />}"#;
    let commit = invoke(
        "commit_frames",
        json!({
            "project":1,"message":"First", "edits":[
                {"x":-30,"y":0,"width":100,"height":90,"content":"return bogus()"},
                {"frame":0,"content":source},
                {"x":130,"y":0,"width":100,"height":90}
            ]
        }),
    )?;
    assert_eq!(commit["structuredContent"]["revisions"][1]["iteration"], 1);
    assert!(
        invoke(
            "commit_frames",
            json!({
                "project":1, "message":"Rejected", "edits":[
                    {"frame":0,"name":"Do not persist"},{"frame":1,"content":"return bogus()"}
                ]
            })
        )
        .is_err()
    );
    assert_eq!(state.borrow().projects[0].log.len(), 2);
    {
        let project = &mut state.borrow_mut().projects[0].project;
        let id = project.scene().0[0].id;
        project
            .execute(hoop_core::Command::Select(id))
            .map_err(|_| "select")?;
    }
    invoke("clear_selection", json!({"project":1}))?;
    assert_eq!(state.borrow().projects[0].project.selected(), None);
    let frame = invoke("get_frame", json!({"project":1,"frame":0}))?;
    let original = &frame["structuredContent"];
    assert!(
        invoke(
            "commit_frames",
            json!({
                "project":1,"message":"Fractional size",
                "edits":[{"frame":0,"x":0,"y":0,"width":100.5,"height":90}]
            })
        )
        .is_err()
    );
    let update = invoke(
        "commit_frames",
        json!({
            "project":1, "message":"Second", "edits":[
                {"frame":0,"name":"Cover"},{"frame":0,"content":source,
                    "x":original["x"], "y":original["y"],
                    "width":original["width"],"height":original["height"]}
            ]
        }),
    )?;
    assert_eq!(update["structuredContent"]["revisions"][0]["iteration"], 2);
    invoke("move_frame", json!({"project":1,"frame":0,"x":100,"y":500}))?;
    invoke(
        "set_favorite",
        json!({"project":1,"frame":0,"favorite":true}),
    )?;
    assert!(
        invoke(
            "add_comment",
            json!({"project":1,"frame":0,"x":150,"y":12,"text":"Bad"})
        )
        .is_err()
    );
    let c = invoke(
        "add_comment",
        json!({"project":1,"frame":0,"x":20,"y":20,"text":"Heading"}),
    )?;
    let cid = &c["structuredContent"]["comment"];
    invoke(
        "add_comment",
        json!({"project":1,"frame":1,"x":10,"y":20,"text":"Other"}),
    )?;
    invoke(
        "add_comment",
        json!({"project":1,"frame":0,"x":50,"y":40,"width":40,"height":30,"text":"Spacing"}),
    )?;
    let result = invoke("get_annotated_frame", json!({"project":1,"frame":0}))?;
    let meta = &result["structuredContent"];
    assert_eq!(meta["iteration"], 2);
    assert_eq!(meta["x"], 100.);
    assert_eq!(meta["favorite"], true);
    let comments = meta["comments"].as_array().ok_or("Missing comments")?;
    assert_eq!(comments.len(), 2);
    assert_eq!(&comments[0]["comment"], cid);
    assert_eq!(comments[0]["author"], "Ari Lee");
    assert_eq!(comments[1]["number"], 2);
    assert_eq!(comments[1]["width"], 40.);
    let png = STANDARD
        .decode(result["content"][1]["data"].as_str().ok_or("No image")?)
        .map_err(|e| e.to_string())?;
    let mut decoder = png::Decoder::new(io::Cursor::new(png))
        .read_info()
        .map_err(|e| e.to_string())?;
    let mut rgba = vec![0; 100 * 90 * 4];
    decoder.next_frame(&mut rgba).map_err(|e| e.to_string())?;
    let pixel = |x: usize, y: usize| {
        let i = (100 * y + x) * 4;
        &rgba[i..i + 4]
    };
    assert_eq!(pixel(5, 5), [255, 0, 0, 255]);
    assert_eq!(pixel(20, 12), [18, 41, 194, 255]);
    assert_eq!(pixel(70, 41), [18, 41, 194, 255]);
    invoke("solve_comment", json!({"comment":cid,"solved":true}))?;
    let solved = invoke("list_comments", json!({"project":1,"solved":true}))?;
    assert_eq!(
        solved["structuredContent"]["comments"][0]["text"],
        "Heading"
    );
    invoke("delete_comment", json!({"comment":cid}))?;
    assert!(matches!(
        saved.borrow().last(),
        Some(Change::DeleteComment(_))
    ));
    assert_eq!(state.borrow().projects[0].comments.len(), 2);
    Ok(())
}

fn exchange(server: &TcpListener, message: &str, auth: Option<&str>) -> io::Result<String> {
    let mut socket = TcpStream::connect(server.local_addr()?)?;
    socket.set_read_timeout(Some(Duration::from_secs(3)))?;
    socket.write_all(message.as_bytes())?;
    let (req, _) = server.accept()?;
    transport::serve(
        req,
        auth,
        Duration::from_millis(100),
        &drop,
        &Renderer::default(),
    )?;
    let mut out = String::new();
    // macOS may reset a socket with unread request bytes after the complete
    // rejection has arrived. A zero-length response ends at the header boundary.
    if let Err(error) = socket.read_to_string(&mut out)
        && !(error.kind() == io::ErrorKind::ConnectionReset
            && out.starts_with("HTTP/1.1 431 ")
            && out.ends_with("\r\nContent-Length: 0\r\n\r\n"))
    {
        return Err(error);
    }
    Ok(out)
}

#[test]
fn real_streamable_http_handshake_and_guards() -> io::Result<()> {
    let server = TcpListener::bind("127.0.0.1:0")?;
    let exchange = |extra: &str, body: Value| -> io::Result<String> {
        exchange(
            &server,
            &format!(
                "POST /mcp HTTP/1.1\r\nHost: {ADDRESS}\r\nConnection: close\r\nContent-Type: application/json\r\n{extra}Content-Length: {}\r\n\r\n{body}",
                body.to_string().len()
            ),
            Some("Bearer test"),
        )
    };
    let init = json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}});
    assert!(exchange("Origin: https://example.org\r\n", init.clone())?.contains("403"));
    assert!(exchange("", init.clone())?.contains("401"));
    let auth = "Authorization: Bearer test\r\n";
    let ok = exchange(auth, init)?;
    assert!(ok.contains("application/json") && ok.contains("2025-06-18"));
    assert!(
        exchange(
            auth,
            json!({"jsonrpc":"2.0","method":"notifications/initialized"})
        )?
        .contains("202")
    );
    let tools = exchange(auth, json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}))?;
    assert!(tools.contains("get_annotated_frame"));
    assert!(tools.contains("open_project"));
    Ok(())
}

#[test]
fn opening_an_empty_project_requires_desktop_confirmation() -> Result<(), String> {
    use std::cell::Cell;
    let state = RefCell::new(Library::default());
    let allow = Cell::new(false);
    let visits = Cell::new(0);
    let apply = |r: Request| {
        let reply = r.apply(&mut state.borrow_mut(), |_| {}, details);
        reply.finish(|destination| {
            assert_eq!(destination, Destination::Project(hoop_core::ProjectId(1)));
            visits.set(visits.get() + 1);
            if allow.get() {
                Ok(())
            } else {
                Err("unsaved draft")
            }
        });
    };
    let renderer = Renderer::default();
    let invoke =
        |name: &str, args: Value| call(json!({"name":name,"arguments":args}), &apply, &renderer);
    invoke("create_project", json!({"name":"Covers"}))?;
    assert!(invoke("open_project", json!({"project":1})).is_err());
    invoke("register_user", json!({"name":"Alma"}))?;
    assert!(invoke("open_project", json!({"project":2})).is_err());
    assert_eq!(visits.get(), 0);
    assert_eq!(
        invoke("open_project", json!({"project":1})),
        Err("unsaved draft".into())
    );
    allow.set(true);
    let answer = invoke("open_project", json!({"project":1}))?;
    assert_eq!(
        answer["structuredContent"],
        json!({"project":1,"name":"Covers","opened":true})
    );
    assert_eq!(visits.get(), 2);
    Ok(())
}

#[test]
fn upload_limits_and_timeout_leave_worker_ready_for_ping() -> io::Result<()> {
    let server = TcpListener::bind("127.0.0.1:0")?;
    let post = |framing: &str| {
        exchange(
            &server,
            &format!(
                "POST /mcp HTTP/1.1\r\nHost: {ADDRESS}\r\nContent-Type: application/json; charset=utf-8\r\n{framing}"
            ),
            None,
        )
    };
    // Keep the client open. No rejection should drain the advertised body.
    assert!(post(&format!("Content-Length: {}\r\n\r\n", LIMIT + 1))?.starts_with("HTTP/1.1 413"));
    let chunked = "Transfer-Encoding: chunked\r\n\r\n";
    assert!(post(&format!("{chunked}1\r\nx\r\n{LIMIT:x}\r\n"))?.starts_with("HTTP/1.1 413"));
    assert!(post(&format!("Content-Length: 1\r\n{chunked}"))?.starts_with("HTTP/1.1 400"));
    assert!(post(&format!("X-Extra: {}", "x".repeat(16 * 1024)))?.starts_with("HTTP/1.1 431"));
    assert!(post("Content-Length: 10\r\n\r\n{")?.starts_with("HTTP/1.1 408"));
    assert!(post("X-Part: ")?.starts_with("HTTP/1.1 408"));

    let ping = r#""jsonrpc":"2.0","id":9,"method":"ping"}"#;
    let reply = post(&format!(
        "Expect: 100-continue\r\n{chunked}1\r\n{{\r\n{:x}\r\n{ping}\r\n0\r\n\r\n",
        ping.len()
    ))?;
    assert!(reply.starts_with("HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 200"));
    assert!(reply.contains(r#""id":9"#) && reply.contains(r#""result":{}"#));
    Ok(())
}

#[test]
fn recovery_reads_unsaved_designs_but_blocks_changes_and_navigation() -> Result<(), String> {
    let mut library = Library::default();
    library.add(details("Recovery".into()));
    let source = "export default () => <div>Original</div>";
    let input = json!({"edits":[{"x":0,"y":0,"width":200,"height":120,"content":source}]});
    let id = hoop_core::ProjectId(1);
    library
        .commit(id, arguments::edits(&input, id)?, "Unsaved", 1)
        .ok_or("commit")?;
    let renderer = Renderer::default();
    let recover = |name: &str, args: Value| {
        call(
            json!({"name":name,"arguments":args}),
            &|r| {
                r.recover(&library).finish(|_| Err("Unexpected navigation"));
            },
            &renderer,
        )
    };
    let args = json!({"project":1,"frame":0});
    let result = recover("get_frame", args.clone())?;
    assert_eq!(result["structuredContent"]["content"], source);
    assert_eq!(result["structuredContent"]["saving_failed"], true);
    let session = recover("list_tabs", json!({}))?;
    assert_eq!(session["structuredContent"]["saving_failed"], true);
    assert_eq!(session["structuredContent"]["active_tab"], 0);
    for (name, args) in [
        ("open_tab", json!({})),
        ("close_tab", json!({"tab":1})),
        ("focus_frame", args),
        ("delete_comment", json!({"comment":1})),
        (
            "commit_frames",
            json!({"project":1,"edits":input["edits"],"message":"Edit"}),
        ),
    ] {
        assert!(matches!(recover(name,args), Err(e) if e.starts_with("Saving stopped")));
    }
    Ok(())
}

#[test]
fn appearance_changes_round_trip_and_reject_unknown_modes() -> Result<(), String> {
    use hoop_core::library::Appearance;

    let state = RefCell::new(Library::default());
    let saved = RefCell::new(Vec::new());
    let renderer = Renderer::default();
    let invoke = |name: &str, args: Value| {
        call(
            json!({"name": name, "arguments": args}),
            &|request| {
                request
                    .apply(
                        &mut state.borrow_mut(),
                        |change| saved.borrow_mut().push(change),
                        details,
                    )
                    .finish(|_| Ok(()));
            },
            &renderer,
        )
    };
    for (mode, key) in [
        (Appearance::Light, "light"),
        (Appearance::Dark, "dark"),
        (Appearance::System, "system"),
    ] {
        invoke("set_appearance", json!({"appearance":key}))?;
        assert_eq!(state.borrow().appearance(), mode);
        assert!(matches!(saved.take().as_slice(), [Change::Appearance(a)] if *a == mode));
        assert_eq!(
            invoke("list_projects", json!({}))?["structuredContent"]["appearance"],
            key
        );
    }
    assert!(invoke("set_appearance", json!({"appearance":"unknown"})).is_err());
    assert_eq!(state.borrow().appearance(), Appearance::System);
    assert!(saved.borrow().is_empty());
    Ok(())
}

#[test]
fn tab_tools_validate_before_saving_and_preserve_ids() -> Result<(), String> {
    let state = RefCell::new(Library::default());
    let saved = RefCell::new(Vec::new());
    let apply = |r: Request| {
        r.apply(
            &mut state.borrow_mut(),
            |c| saved.borrow_mut().push(c),
            details,
        )
        .finish(|_| Ok(()));
    };
    let renderer = Renderer::default();
    let invoke = |name: &str, args: Value| {
        call(json!({"name":name,"arguments":args}), &apply, &renderer)
            .map(|v| v["structuredContent"].clone())
    };
    invoke("register_user", json!({"name":"Ari"}))?;
    invoke(
        "create_project",
        json!({"name":"Paper","open_in_new_tab":false}),
    )?;
    assert_eq!(
        invoke(
            "create_project",
            json!({"name":"Ink","open_in_new_tab":true})
        )?["tab"],
        2
    );
    assert_eq!(invoke("list_tabs", json!({}))?["tabs"][0]["name"], "Paper");
    assert_eq!(invoke("open_tab", json!({}))?["active_tab"], 3);
    assert_eq!(
        invoke("open_project", json!({"project":2,"replace_tab":1}))?["tab"],
        1
    );
    assert_eq!(
        invoke("move_tab", json!({"tab":1,"position":2}))?["tabs"][2]["tab"],
        1
    );
    assert!(invoke("reorder_tabs", json!({"tabs":[1,1,3]})).is_err());
    assert_eq!(invoke("list_tabs", json!({}))?["tabs"][0]["tab"], 2);
    invoke("reorder_tabs", json!({"tabs":[3,2,1]}))?;
    // Both tabs now show Ink. Only the active view should follow set_camera.
    invoke("set_camera", json!({"project":2,"x":90,"y":30,"zoom":2}))?;
    invoke("select_tab", json!({"tab":2}))?;
    assert_eq!(
        invoke("list_frames", json!({"project":2}))?["camera"]["zoom"],
        1.0
    );
    assert_eq!(invoke("close_tab", json!({"tab":2}))?["active_tab"], 1);
    assert_eq!(
        invoke("list_frames", json!({"project":2}))?["camera"]["zoom"],
        2.0
    );
    let home = invoke("select_tab", json!({"tab":0}))?;
    assert_eq!(home["active_tab"], 0);
    assert_eq!(home["tabs"].as_array().map(Vec::len), Some(2));
    assert!(invoke("close_tab", json!({"tab":0})).is_err());
    for args in [
        json!({"replace_tab":99}),
        json!({"open_in_new_tab":true,"replace_tab":1}),
        json!({"open_in_new_tab":"yes"}),
    ] {
        let mut args = args;
        args["name"] = json!("Invalid");
        assert!(invoke("create_project", args).is_err());
    }
    state.borrow_mut().tabs.draft = true;
    assert!(
        invoke(
            "create_project",
            json!({"name":"Blocked","open_in_new_tab":true})
        )
        .is_err()
    );
    assert_eq!(state.borrow().projects.len(), 2);
    assert_eq!(saved.borrow().len(), 4);
    Ok(())
}

#[test]
fn external_threads_round_trip_and_invalid_links_never_mutate() -> Result<(), String> {
    let state = RefCell::new(Library::default());
    let saved = RefCell::new(Vec::new());
    let apply = |r: Request| {
        r.apply(
            &mut state.borrow_mut(),
            |change| saved.borrow_mut().push(change),
            details,
        )
        .finish(|_| Ok(()));
    };
    let renderer = Renderer::default();
    let invoke = |name: &str, args: Value| {
        call(json!({"name":name,"arguments":args}), &apply, &renderer)
            .map(|v| v["structuredContent"].clone())
    };
    let created = invoke("create_project", json!({"name":"Manual"}))?;
    assert_eq!(created.get("thread"), Some(&Value::Null));
    let id = "0192a679-b22c-7ca5-8bac-76349752d008";
    for provider in Provider::ALL {
        let link = json!({"provider":provider.key(),"threadId":id});
        let created = invoke("create_project", json!({"name":"Linked","thread":link}))?;
        assert_eq!(created["thread"], link);
        let updated = invoke("set_thread", json!({"project":1,"thread":link}))?;
        assert_eq!(updated["thread"], link);
        let rows = invoke("list_projects", json!({}))?;
        assert_eq!(rows["projects"][0]["thread"], link);
        assert!(rows["projects"][0].get("external_thread").is_none());
    }
    let before = invoke("list_projects", json!({}))?;
    let count = saved.borrow().len();
    for invalid in [
        json!(0),
        json!(1),
        json!(id),
        json!({}),
        json!({"provider":"unknown","threadId":id}),
        json!({"provider":"codex","threadId":0}),
        json!({"provider":"codex","threadId":""}),
        json!({"provider":"codex","threadId":"two words"}),
        json!({"provider":"codex","threadId":"x".repeat(257)}),
        json!({"provider":"codex","threadId":id,"other":true}),
        json!({"provider":"codex"}),
    ] {
        assert!(invoke("create_project", json!({"name":"Invalid","thread":invalid})).is_err());
        assert!(invoke("set_thread", json!({"project":1,"thread":invalid})).is_err());
    }
    assert!(invoke("set_thread", json!({"project":1})).is_err());
    assert_eq!(saved.borrow().len(), count);
    assert_eq!(invoke("list_projects", json!({}))?, before);
    for link in [Value::Null, json!({"provider":"codex","threadId":null})] {
        let updated = invoke("set_thread", json!({"project":1,"thread":link}))?;
        assert_eq!(updated.get("thread"), Some(&Value::Null));
        assert_eq!(
            invoke("list_projects", json!({}))?["projects"][0].get("thread"),
            Some(&Value::Null)
        );
    }
    Ok(())
}
