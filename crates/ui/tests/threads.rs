use hoop_core::{
    ProjectId,
    library::{Change, Details, Entry, Library, Provider, ThreadRef},
};
use hoop_design::chrome::{Action, Controls};
use hoop_ui::desktop::{
    Desktop, Host, PreviewRequest, Update,
    threads::{Request, Response, Thread},
};
use rune::{Env, Runtime};
use std::{cell::RefCell, rc::Rc};
#[derive(Clone, Default)]
struct Harness(Rc<RefCell<Vec<Request>>>);
impl Host for Harness {
    fn start(&mut self, _: rune::Waker) {}
    fn poll(&mut self) -> Option<Update> {
        None
    }
    fn request(&self, _: &Entry, _: PreviewRequest) {}
    fn now(&self) -> i64 {
        123
    }
    fn date(&self, _: i64) -> String {
        "19 Dec".into()
    }
    fn time(&self, _: i64) -> String {
        "13:52".into()
    }
    fn save(&mut self, _: Change) {}
    fn integrated(&self) -> bool {
        true
    }
    fn thread_request(&self, request: Request) -> bool {
        self.0.borrow_mut().push(request);
        true
    }
    fn local_details(&self, name: String) -> Details {
        Details {
            name,
            thread: None,
            created: 1,
            date: "Today".into(),
        }
    }
}
fn thread(id: &str, unavailable: Option<&'static str>) -> Thread {
    Thread {
        id: id.into(),
        name: "Brand identity".into(),
        updated: 121,
        unavailable,
    }
}
fn canvas(host: &Harness) -> Runtime<Desktop> {
    canvas_with_width(host, 1080.)
}

fn canvas_with_width(host: &Harness, width: f32) -> Runtime<Desktop> {
    named_canvas(host, width, "Forma")
}

fn named_canvas(host: &Harness, width: f32, title: &str) -> Runtime<Desktop> {
    let mut lib = Library::default();
    lib.register("Alma");
    for name in [title, "Other"] {
        lib.add(host.local_details(name.into()));
    }
    let mut desktop = Desktop::new(lib, Box::new(host.clone()));
    let id = ProjectId(1);
    desktop.act(Action::Open(id));
    let mut rt = Runtime::new(
        desktop,
        |s, cx| s.view(cx).into(),
        (width, 800.),
        Env::new(false, 1.),
    );
    rt.poll = Some(|s, now, tx| s.tips().tick(now, tx));
    rt.frame(0.);
    rt
}

#[test]
fn tooltip_tracks_a_thread_lookup_without_pointer_motion() -> Result<(), &'static str> {
    let mut rt = canvas(&Harness::default());
    rt.click("threads");
    rt.frame(0.016);
    rt.update(|s, _| s.thread_response(Response::Recent(2, Ok(vec![thread("a", None)]))));
    rt.frame(0.016);
    rt.click("choose-0");
    rt.frame(0.016);
    rt.settle_all();
    let (x, y) = rt.find("threads").ok_or("link")?;
    rt.pointer_move(x, y);
    rt.frame(0.016);
    rt.frame(0.45);
    assert!(rt.find("hoop-tip").is_some());
    let mut updated = thread("a", None);
    updated.name = "Fresh title".into();
    rt.update(|s, _| s.thread_response(Response::Read("a".into(), Ok(updated))));
    rt.frame(0.016);
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("Fresh title"))
    );
    Ok(())
}

#[test]
fn recent_threads_expand_once_per_opening_and_never_exceed_ten() -> Result<(), &'static str> {
    let host = Harness::default();
    let mut rt = canvas(&host);
    for count in [5, 6, 10, 14] {
        rt.click("threads");
        rt.frame(0.016);
        let generation = match host.0.borrow().last() {
            Some(Request::Recent(n)) => *n,
            _ => return Err("Expected a fresh request on opening"),
        };
        let rows = (1..=count)
            .map(|i| thread(&format!("thread-{i}"), None))
            .collect();
        rt.update(|s, _| s.thread_response(Response::Recent(generation, Ok(rows))));
        rt.frame(0.016);
        assert!(rt.find("choose-4").is_some());
        assert!(rt.find("choose-5").is_none());
        assert_eq!(rt.find("more-threads").is_some(), count > 5);
        if count > 5 {
            let requests = host.0.borrow().len();
            rt.click("more-threads");
            rt.frame(0.016);
            assert!(rt.find("more-threads").is_none());
            assert!(rt.find("choose-5").is_some());
            assert_eq!(rt.find("choose-6").is_some(), count > 6);
            assert_eq!(rt.find("choose-9").is_some(), count >= 10);
            assert!(rt.find("choose-10").is_none());
            assert_eq!(host.0.borrow().len(), requests);
        }
        if count == 14 {
            rt.click("choose-9");
            rt.frame(0.016);
            assert!(
                matches!(host.0.borrow().last(),Some(Request::Watch(Some(key))) if key=="thread-10")
            );
        } else {
            rt.update(|s, _| s.act(Action::CloseMenu));
            rt.frame(0.016);
        }
        assert!(rt.find("thread-menu").is_none());
    }
    Ok(())
}

#[test]
fn feedback_requires_a_live_exact_link_and_one_explicit_click() {
    let host = Harness::default();
    let id = ProjectId(1);
    let mut rt = canvas(&host);
    rt.click("threads");
    rt.frame(0.016);
    assert!(matches!(host.0.borrow().last(), Some(Request::Recent(2))));
    rt.update(|s, _| s.thread_response(Response::Recent(2, Ok(vec![thread("a", None)]))));
    rt.frame(0.016);
    let heading = rt.find("thread-heading");
    let provider = rt.find("thread-provider");
    assert!(
        matches!((heading,provider), (Some((x,y)),Some((px,py))) if px>x && (py-y).abs()<=1.),
        "header {heading:?}, logo {provider:?}"
    );
    rt.click("choose-0");
    rt.frame(0.016);
    assert!(matches!(host.0.borrow().last(),Some(Request::Watch(Some(key))) if key=="a"));
    for response in [
        Ok(thread("other", None)),
        Ok(thread("a", Some("Busy"))),
        Err("Offline".into()),
    ] {
        rt.update(|s, _| s.thread_response(Response::Read("a".into(), response)));
        rt.frame(0.016);
        assert!(rt.find("ask-agent-1-3").is_none());
        assert!(rt.find("review-divider").is_none());
    }
    rt.update(|s, _| s.thread_response(Response::Read("a".into(), Ok(thread("a", None)))));
    rt.frame(0.016);
    let divider = rt.find("review-divider");
    assert!(
        matches!((rt.find("threads"),divider,rt.find("ask-agent-1-3")),
        (Some((link,_)), Some((line,y)), Some((ask,ay))) if link<line && line<ask && (y-ay).abs()<=1.)
    );
    rt.click("ask-agent-1-3");
    rt.frame(0.016);
    assert!(rt.find("ask-agent-1-3").is_none());
    rt.update(|s, _| {
        s.act(Action::Ask(id, 3));
        s.act(Action::Open(ProjectId(2)));
        s.act(Action::Ask(id, 3));
        s.thread_response(Response::Sent(id, "a".into(), Ok("Request sent")));
        s.act(Action::Back);
        s.act(Action::Lookup(id));
        s.act(Action::Lookup(id));
    });
    let requests = host.0.borrow();
    assert_eq!(
        requests
            .iter()
            .filter(|r| matches!(r, Request::Ask(..)))
            .count(),
        1
    );
    assert!(
        requests
            .iter()
            .any(|r| matches!(r,Request::Ask(p,k) if *p==id && k=="a"))
    );
    assert!(!requests.iter().any(|r| matches!(r, Request::Lookup(_))));
}

#[test]
fn unknown_delivery_blocks_retries_across_navigation_until_acknowledged() {
    use hoop_ui::desktop::threads::SendError;
    for width in [410., 1080.] {
        let host = Harness::default();
        let mut rt = canvas_with_width(&host, width);
        let id = ProjectId(1);
        rt.update(|s, _| {
            s.library.link(id, ThreadRef::new(Provider::Codex, "a"));
            s.act(Action::Open(id));
            s.thread_response(Response::Read("a".into(), Ok(thread("a", None))));
            s.act(Action::Ask(id, 2));
            s.act(Action::Open(ProjectId(2)));
            s.thread_response(Response::Sent(id, "a".into(), Err(SendError::Unconfirmed)));
        });
        rt.frame(0.016);
        assert!(rt.find("delivery-warning").is_none());
        rt.update(|s, _| {
            s.act(Action::Open(id));
            s.thread_response(Response::Read("a".into(), Ok(thread("a", None))));
            s.act(Action::Ask(id, 4));
        });
        rt.frame(0.016);
        assert!(rt.find("ask-agent-1-4").is_none());
        assert!(rt.find("delivery-warning").is_some());
        rt.click("delivery-warning");
        rt.frame(0.016);
        assert!(rt.find("dismiss-delivery").is_some());
        rt.click("dismiss-delivery");
        rt.frame(0.016);
        assert!(rt.find("delivery-warning").is_none());
        assert!(rt.find("ask-agent-1-5").is_some());
        assert_eq!(
            host.0
                .borrow()
                .iter()
                .filter(|r| matches!(r, Request::Ask(..)))
                .count(),
            1
        );
    }
}

#[test]
fn manual_picker_and_mcp_share_the_full_external_identity() -> Result<(), &'static str> {
    let host = Harness::default();
    let mut rt = canvas(&host);
    let id = ProjectId(1);
    let key = "0192a679-b22c-7ca5-8bac-76349752d008";
    let link = ThreadRef::new(Provider::Codex, key).ok_or("invalid fixture")?;
    assert!(rt.state.library.projects[0].details.thread.is_none());

    rt.click("threads");
    rt.frame(0.016);
    // Two conversations with identical titles and identical displayed suffixes.
    let rows = vec![
        thread("other-9752d008", None),
        thread(key, Some("Working…")),
    ];
    rt.update(|s, _| s.thread_response(Response::Recent(2, Ok(rows))));
    rt.frame(0.016);
    rt.click("choose-1");
    rt.frame(0.016);
    assert!(matches!(host.0.borrow().last(), Some(Request::Watch(Some(k))) if k == key));
    assert_eq!(
        rt.state.library.projects[0].details.thread.as_ref(),
        Some(&link)
    );
    rt.update(|s, _| {
        let mut d = s.library.projects[1].details.clone();
        d.thread = Some(link);
        hoop_mcp::create_project(&mut s.library, d);
        assert_eq!(
            s.library.projects[0].details.thread,
            s.library.projects[2].details.thread
        );
        s.thread_response(Response::Read(key.into(), Ok(thread(key, None))));
        s.library.link(id, ThreadRef::new(Provider::Pi, key));
        s.thread_changed(id);
        s.act(Action::Lookup(id));
        s.act(Action::Ask(id, 4));
    });
    rt.frame(0.016);
    assert!(matches!(host.0.borrow().last(), Some(Request::Watch(None))));
    assert!(rt.find("ask-agent-1-4").is_none());
    let requests = host.0.borrow().len();
    rt.click("threads");
    rt.frame(0.016);
    assert_eq!(requests, host.0.borrow().len());
    assert!(rt.find("choose-0").is_none());
    assert!(rt.find("more-threads").is_none());
    let linked = rt.find("linked").ok_or("linked")?;
    let unlink = rt.find("unlink").ok_or("unlink")?;
    assert!((linked.1 - unlink.1).abs() <= 1. && unlink.0 > linked.0);
    let menu = rt.presented("thread-menu").ok_or("menu")?.0;
    let button = rt.presented("threads").ok_or("button")?.0;
    assert!((menu[0] - button[0]).abs() <= 1.);
    rt.click("unlink");
    rt.frame(0.016);
    assert!(rt.state.library.projects[0].details.thread.is_none());
    assert!(rt.state.library.projects[2].details.thread.is_some());
    Ok(())
}

#[test]
fn review_action_keeps_link_and_follow_in_place() -> Result<(), &'static str> {
    for width in [410., 1080.] {
        let host = Harness::default();
        let mut rt = named_canvas(
            &host,
            width,
            "A long project title that fills the entire canvas toolbar",
        );
        let before = rt.find("threads");
        let follow = rt.find("follow-agent");
        let (link_x, link_y) = before.ok_or("link")?;
        let (follow_x, follow_y) = follow.ok_or("follow")?;
        rt.update(|s, _| {
            let id = ProjectId(1);
            s.library.link(id, ThreadRef::new(Provider::Codex, "a"));
            s.thread_changed(id);
        });
        rt.frame(0.016);
        assert_eq!(rt.find("threads"), before);
        rt.update(|s, _| s.thread_response(Response::Read("a".into(), Ok(thread("a", None)))));
        rt.frame(0.016);
        rt.frame(1.);
        assert_eq!(rt.find("threads"), before);
        assert_eq!(rt.find("follow-agent"), follow);
        let (ask_x, ask_y) = rt.find("ask-agent-1-2").ok_or("review")?;
        assert!(link_x < follow_x && follow_x < ask_x);
        assert!((follow_y - link_y).abs() <= 1.);
        assert!((follow_y - ask_y).abs() <= 1.);
        for following in [true, false] {
            rt.click("follow-agent");
            rt.frame(0.016);
            assert_eq!(rt.state.library.projects[0].activity().follow, following);
            assert_eq!(rt.find("follow-agent"), follow);
            assert!(rt.find("ask-agent-1-2").is_some());
        }
    }
    Ok(())
}

#[test]
fn failed_send_shows_details_and_dismissal_never_resends() {
    use hoop_ui::desktop::threads::SendError;
    for width in [410., 1080.] {
        let host = Harness::default();
        let mut rt = canvas_with_width(&host, width);
        let id = ProjectId(1);
        rt.update(|s, _| {
            s.library.link(id, ThreadRef::new(Provider::Codex, "a"));
            s.act(Action::Open(id));
            s.thread_response(Response::Read("a".into(), Ok(thread("a", None))));
            s.act(Action::Ask(id, 2));
            let failure = SendError::Failed("Codex declined the request.".into());
            s.thread_response(Response::Sent(id, "a".into(), Err(failure)));
        });
        rt.frame(0.016);
        assert!(rt.find("ask-agent-1-2").is_none());
        rt.click("delivery-warning");
        rt.frame(0.016);
        assert!(rt.find("thread-status").is_some());
        rt.click("dismiss-delivery");
        rt.frame(0.016);
        assert!(rt.find("delivery-warning").is_none());
        assert!(rt.find("ask-agent-1-3").is_some());
        assert_eq!(
            host.0
                .borrow()
                .iter()
                .filter(|r| matches!(r, Request::Ask(..)))
                .count(),
            1
        );
    }
}
