//! Window-local slots. Only IDs live here. Projects own their camera and scene.
use crate::ProjectId;
use alloc::{collections::BTreeMap, vec, vec::Vec};
use core::cell::Cell;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tab {
    pub id: u64,
    pub project: Option<ProjectId>,
}

/// Durable navigation only. Preview residency and layout depend on the running window.
#[derive(Debug)]
pub struct Session {
    pub slots: Vec<Tab>,
    pub active: u64,
    pub last: u64,
}

pub enum Command<'a> {
    New(Option<ProjectId>),
    Replace(u64, Option<ProjectId>),
    Select(u64),
    Close(u64),
    Move(u64, usize),
    Order(&'a [u64]),
}

/// Reordering and closing a background tab must leave any editor in place.
/// Explicit selection also returns from Settings, even for the same slot.
#[derive(Clone, Copy, Default)]
enum Pending {
    #[default]
    None,
    Layout,
    Activate,
}

pub struct Tabs {
    slots: Vec<Tab>,
    active: usize,
    last: u64,
    pending: Pending,
    // Layout can change between commands. Project the active slot into view
    // without mutating the order on resize.
    visible: Cell<usize>,
    recent: Vec<ProjectId>,
    pub draft: bool,
}

impl Default for Tabs {
    fn default() -> Self {
        Self::new(
            vec![Tab {
                id: 1,
                project: None,
            }],
            0,
            1,
        )
    }
}

impl Tabs {
    fn new(slots: Vec<Tab>, active: usize, last: u64) -> Self {
        Self {
            slots,
            active,
            last,
            pending: Pending::None,
            visible: Cell::new(usize::MAX),
            recent: Vec::new(),
            draft: false,
        }
    }

    pub fn restore(session: Session) -> Self {
        let Some(active) = session.slots.iter().position(|t| t.id == session.active) else {
            return Self::default();
        };
        let mut tabs = Self::new(session.slots, active, session.last);
        if let Some(project) = tabs.active().project {
            tabs.touch(project);
        }
        tabs
    }

    /// Drain the durable snapshot and the window-local navigation intent together.
    pub fn take_update(&mut self) -> Option<(Session, bool)> {
        let activate = match core::mem::take(&mut self.pending) {
            Pending::None => return None,
            Pending::Layout => false,
            Pending::Activate => true,
        };
        Some((
            Session {
                active: self.active().id,
                last: self.last,
                slots: self.slots.clone(),
            },
            activate,
        ))
    }

    pub fn active(&self) -> Tab {
        self.slots[self.active]
    }
    pub fn slots(&self) -> &[Tab] {
        &self.slots
    }
    pub fn capacity(&self, n: usize) {
        self.visible.set(n.max(1));
    }

    pub fn displayed(&self, i: usize) -> Tab {
        let end = self.visible.get() - 1;
        let index = if self.active > end && i == end {
            self.active
        } else if self.active > end && i == self.active {
            end
        } else {
            i
        };
        self.slots[index]
    }

    pub fn warm(&self, p: ProjectId) -> bool {
        self.recent.contains(&p)
    }

    /// Keep three working sets including the foreground. Hover may warm a
    /// background tab but cannot evict the project being edited.
    pub fn touch(&mut self, p: ProjectId) {
        self.recent.retain(|&id| id != p);
        self.recent.push(p);
        if self.recent.len() > 3 {
            let index = usize::from(Some(self.recent[0]) == self.active().project);
            self.recent.remove(index);
        }
    }

    fn index(&self, id: u64) -> Result<usize, &'static str> {
        self.slots
            .iter()
            .position(|t| t.id == id)
            .ok_or("Unknown tab")
    }

    pub fn check_open(&self, replace: Option<u64>) -> Result<(), &'static str> {
        if let Some(id) = replace {
            self.index(id)?;
        }
        if self.draft {
            return Err("Finish the current draft in Hoop before switching projects");
        }
        Ok(())
    }

    fn reveal(&mut self) {
        let to = self.active.min(self.visible.get() - 1);
        self.slots.swap(self.active, to);
        self.active = to;
    }

    pub fn apply(&mut self, command: Command<'_>) -> Result<Tab, &'static str> {
        let before = self.active();
        let explicit = matches!(command, Command::Replace(..) | Command::Select(_));
        let tab = self.execute(command)?;
        if explicit || before != tab {
            self.pending = Pending::Activate;
        } else if matches!(self.pending, Pending::None) {
            self.pending = Pending::Layout;
        }
        Ok(tab)
    }

    fn execute(&mut self, command: Command<'_>) -> Result<Tab, &'static str> {
        let current = self.active();
        match command {
            Command::Move(id, to) => {
                let from = self.index(id)?;
                if to >= self.slots.len() {
                    return Err("Invalid tab position");
                }
                let tab = self.slots.remove(from);
                self.slots.insert(to, tab);
                self.active = self.index(current.id)?;
                return Ok(current);
            }
            Command::Order(ids) => {
                if ids.len() != self.slots.len() {
                    return Err("Supply every tab once");
                }
                let mut by_id: BTreeMap<_, _> = self.slots.iter().map(|t| (t.id, *t)).collect();
                self.slots = ids
                    .iter()
                    .map(|id| by_id.remove(id).ok_or("Unknown or duplicate tab"))
                    .collect::<Result<_, _>>()?;
                self.active = self.index(current.id)?;
                return Ok(current);
            }
            Command::New(project) => {
                self.check_open(None)?;
                self.last += 1;
                self.active = self.slots.len();
                self.slots.push(Tab {
                    id: self.last,
                    project,
                });
            }
            Command::Replace(id, project) => {
                self.check_open(Some(id))?;
                self.active = self.index(id)?;
                self.slots[self.active].project = project;
            }
            Command::Select(id) => {
                self.check_open(Some(id))?;
                // Materialize the projected order first, so the displaced
                // visible tab takes the chosen menu row even after resizing.
                self.reveal();
                self.active = self.index(id)?;
            }
            Command::Close(id) => {
                let index = self.index(id)?;
                if id == current.id {
                    self.check_open(None)?;
                }
                self.slots.remove(index);
                if self.slots.is_empty() {
                    self.last += 1;
                    self.slots.push(Tab {
                        id: self.last,
                        project: None,
                    });
                }
                self.active = if current.id == id {
                    index.min(self.slots.len() - 1)
                } else {
                    self.index(current.id)?
                };
            }
        }
        self.reveal();
        self.recent
            .retain(|p| self.slots.iter().any(|t| t.project == Some(*p)));
        if let Some(p) = self.active().project {
            self.touch(p);
        }
        Ok(self.active())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closing_last_tab_keeps_a_fresh_slot_and_rejects_stale_calls() -> Result<(), &'static str> {
        let mut tabs = Tabs::default();
        tabs.apply(Command::Replace(1, Some(ProjectId(7))))?;
        tabs.draft = true;
        assert!(tabs.apply(Command::Close(1)).is_err());
        tabs.draft = false;
        let home = tabs.apply(Command::Close(1))?;
        assert_eq!(home.project, None);
        assert_ne!(home.id, 1);
        assert!(tabs.apply(Command::Select(1)).is_err());
        assert!(!tabs.warm(ProjectId(7)));
        Ok(())
    }

    #[test]
    fn shrinking_the_window_preserves_order_until_selection() -> Result<(), &'static str> {
        let mut tabs = Tabs::default();
        for _ in 2..=5 {
            tabs.apply(Command::New(None))?;
        }
        tabs.capacity(3);
        assert_eq!(tabs.displayed(2).id, 5);
        assert_eq!(tabs.displayed(4).id, 3);
        assert_eq!(tabs.slots()[2].id, 3);
        tabs.apply(Command::Select(4))?;
        assert_eq!(tabs.slots()[2].id, 4);
        assert_eq!(tabs.displayed(3).id, 5);
        Ok(())
    }
}
