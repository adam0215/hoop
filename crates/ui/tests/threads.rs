use hoop_core::{
    ProjectId, ThreadId,
    library::{Change, Details, Entry, Library, Provider},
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
            provider: Provider::Local,
            external_thread: String::new(),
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
#[test]
fn feedback_requires_a_live_exact_link_and_one_explicit_click() {
    let host = Harness::default();
    let mut lib = Library::default();
    lib.register("Alma");
    for name in ["Forma", "Other"] {
        lib.add(host.local_details(name.into()), ThreadId(0));
    }
    let mut desktop = Desktop::new(lib, Box::new(host.clone()));
    let id = ProjectId(1);
    desktop.act(Action::Open(id));
    let mut rt = Runtime::new(
        desktop,
        |s, cx| s.view(cx).into(),
        (1080., 800.),
        Env::new(false, 1.),
    );
    rt.frame(0.);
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
        s.thread_response(Response::Sent(id, "a".into(), Ok(())));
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
