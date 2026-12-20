//! Record preview demand and persistent mutations from a headless desktop.
use hoop_core::library::{Change, Details, Entry};
use hoop_ui::desktop::{Host, PreviewRequest, Update};
use std::{cell::RefCell, rc::Rc};

#[derive(Clone)]
pub struct Recorder {
    pub clock: i64,
    pub requests: Rc<RefCell<Vec<PreviewRequest>>>,
    pub saved: Rc<RefCell<Vec<Change>>>,
}

impl Default for Recorder {
    fn default() -> Self {
        Self {
            clock: 1,
            requests: Rc::default(),
            saved: Rc::default(),
        }
    }
}

impl Host for Recorder {
    fn start(&mut self, _: rune::Waker) {}
    fn poll(&mut self) -> Option<Update> {
        None
    }
    fn request(&self, _: &Entry, request: PreviewRequest) {
        self.requests.borrow_mut().push(request);
    }
    fn clear_visible(&self) {
        self.requests.borrow_mut().clear();
    }
    fn now(&self) -> i64 {
        self.clock
    }
    fn date(&self, _: i64) -> String {
        "Today".into()
    }
    fn time(&self, _: i64) -> String {
        "15:00".into()
    }
    fn save(&mut self, change: Change) {
        self.saved.borrow_mut().push(change);
    }
    fn local_details(&self, name: String) -> Details {
        Details {
            name,
            thread: None,
            created: 1,
            date: self.date(1),
        }
    }
}
