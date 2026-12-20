//! Each tab owns a view of a shared project. Projects is outside the tab order.
use crate::{Camera, ProjectId, TabId};
use alloc::{collections::BTreeMap, vec::Vec};
use core::cell::Cell;

/// Projects is a permanent destination outside the ordered, closable tabs.
pub const HOME_ID: TabId = TabId(0);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tab {
    pub id: TabId,
    pub project: Option<ProjectId>,
    pub camera: Camera,
}

/// Durable navigation only. Preview residency and layout depend on the running window.
#[derive(Debug)]
pub struct Session {
    pub slots: Vec<Tab>,
    pub active: TabId,
    pub last: TabId,
}

/// ```compile_fail
/// use hoop_core::{ProjectId, tabs::Command};
/// let _ = Command::Select(ProjectId(1));
/// ```
pub enum Command<'a> {
    New(Option<ProjectId>),
    Replace(TabId, Option<ProjectId>),
    Select(TabId),
    Close(TabId),
    Move(TabId, usize),
    Order(&'a [TabId]),
}

impl Command<'_> {
    /// Opening a project from Projects always creates a tab.
    pub fn open(project: ProjectId, replace: Option<TabId>) -> Self {
        match replace {
            Some(id) => Self::Replace(id, Some(project)),
            None => Self::New(Some(project)),
        }
    }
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
    active: Option<usize>,
    last: TabId,
    pending: Pending,
    // Layout can change between commands. Project the active slot into view
    // without mutating the order on resize.
    visible: Cell<usize>,
    recent: Vec<ProjectId>,
    pub draft: bool,
}

impl Default for Tabs {
    fn default() -> Self {
        Self::new(Vec::new(), None, HOME_ID)
    }
}

impl Tabs {
    fn new(slots: Vec<Tab>, active: Option<usize>, last: TabId) -> Self {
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
        let active = session.slots.iter().position(|t| t.id == session.active);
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

    /// Only actual tabs can be replaced when opening a project.
    pub fn active_slot(&self) -> Option<TabId> {
        self.active.map(|i| self.slots[i].id)
    }

    pub fn active(&self) -> Tab {
        self.active.map_or(
            Tab {
                id: HOME_ID,
                project: None,
                camera: Camera::default(),
            },
            |i| self.slots[i],
        )
    }

    pub(crate) fn set_camera(&mut self, project: ProjectId, camera: Camera) {
        if let Some(i) = self.active
            && self.slots[i].project == Some(project)
        {
            self.slots[i].camera = camera;
        }
    }

    pub fn slots(&self) -> &[Tab] {
        &self.slots
    }

    pub fn capacity(&self, n: usize) {
        self.visible.set(n.max(1));
    }

    pub fn displayed(&self, i: usize) -> Tab {
        let Some(active) = self.active else {
            return self.slots[i];
        };
        let end = self.visible.get() - 1;
        let index = if active > end && i == end {
            active
        } else if active > end && i == active {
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

    fn index(&self, id: TabId) -> Result<usize, &'static str> {
        self.slots
            .iter()
            .position(|t| t.id == id)
            .ok_or("Unknown tab")
    }

    /// Resolve the destination before allocating a project. Durable tab IDs
    /// must fit the signed integer used by the session store.
    pub fn check_open(&self, replace: Option<TabId>) -> Result<TabId, &'static str> {
        self.check_navigation()?;
        if let Some(id) = replace {
            self.index(id)?;
            return Ok(id);
        }
        self.last
            .checked_next()
            .filter(|id| i64::try_from(id.0).is_ok())
            .ok_or("Tab ID exhausted")
    }

    fn check_navigation(&self) -> Result<(), &'static str> {
        if self.draft {
            return Err("Finish the current draft in Hoop before switching projects");
        }
        Ok(())
    }

    fn reveal(&mut self) {
        let Some(active) = self.active else { return };
        let to = active.min(self.visible.get() - 1);
        self.slots.swap(active, to);
        self.active = Some(to);
    }

    pub(crate) fn apply(
        &mut self,
        command: Command<'_>,
        camera: Camera,
    ) -> Result<Tab, &'static str> {
        let before = self.active();
        let explicit = matches!(command, Command::Replace(..) | Command::Select(_));
        let tab = self.execute(command, camera)?;
        if explicit || before != tab {
            self.pending = Pending::Activate;
        } else if matches!(self.pending, Pending::None) {
            self.pending = Pending::Layout;
        }
        Ok(tab)
    }

    fn execute(&mut self, command: Command<'_>, camera: Camera) -> Result<Tab, &'static str> {
        let current = self.active();
        match command {
            Command::Move(id, to) => {
                let from = self.index(id)?;
                if to >= self.slots.len() {
                    return Err("Invalid tab position");
                }
                let tab = self.slots.remove(from);
                self.slots.insert(to, tab);
                self.active = self.slots.iter().position(|t| t.id == current.id);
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
                self.active = self.slots.iter().position(|t| t.id == current.id);
                return Ok(current);
            }
            Command::New(project) => {
                self.last = self.check_open(None)?;
                self.active = Some(self.slots.len());
                self.slots.push(Tab {
                    id: self.last,
                    project,
                    camera,
                });
            }
            Command::Replace(id, project) => {
                self.check_navigation()?;
                let index = self.index(id)?;
                self.active = Some(index);
                if self.slots[index].project != project {
                    self.slots[index] = Tab {
                        id,
                        project,
                        camera,
                    };
                }
            }
            Command::Select(HOME_ID) => {
                self.check_navigation()?;
                self.active = None;
            }
            Command::Select(id) => {
                self.check_open(Some(id))?;
                // Materialize the projected order first, so the displaced
                // visible tab takes the chosen menu row even after resizing.
                self.reveal();
                self.active = Some(self.index(id)?);
            }
            Command::Close(id) => {
                let index = self.index(id)?;
                if id == current.id {
                    self.check_navigation()?;
                }
                self.slots.remove(index);
                self.active = if current.id == id {
                    self.slots.len().checked_sub(1).map(|last| index.min(last))
                } else {
                    self.slots.iter().position(|t| t.id == current.id)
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
    fn exhausted_tab_ids_never_wrap_to_home() {
        let mut tabs = Tabs::restore(Session {
            slots: Vec::new(),
            active: HOME_ID,
            last: TabId(u64::MAX),
        });
        assert!(tabs.apply(Command::New(None), Camera::default()).is_err());
        assert_eq!(tabs.active().id, HOME_ID);
        assert!(tabs.slots().is_empty());
        assert!(tabs.take_update().is_none());
    }

    #[test]
    fn closing_last_tab_returns_home_and_rejects_stale_calls() -> Result<(), &'static str> {
        let mut tabs = Tabs::default();
        tabs.apply(Command::New(Some(ProjectId(7))), Camera::default())?;
        tabs.draft = true;
        assert!(
            tabs.apply(Command::Close(TabId(1)), Camera::default())
                .is_err()
        );
        tabs.draft = false;
        let home = tabs.apply(Command::Close(TabId(1)), Camera::default())?;
        assert_eq!(home.project, None);
        assert_ne!(home.id, TabId(1));
        assert!(
            tabs.apply(Command::Select(TabId(1)), Camera::default())
                .is_err()
        );
        assert!(!tabs.warm(ProjectId(7)));
        Ok(())
    }

    #[test]
    fn shrinking_the_window_preserves_order_until_selection() -> Result<(), &'static str> {
        let mut tabs = Tabs::default();
        for _ in 1..=5 {
            tabs.apply(Command::New(None), Camera::default())?;
        }
        tabs.capacity(3);
        assert_eq!(tabs.displayed(2).id, TabId(5));
        assert_eq!(tabs.displayed(4).id, TabId(3));
        assert_eq!(tabs.slots()[2].id, TabId(3));
        tabs.apply(Command::Select(TabId(4)), Camera::default())?;
        assert_eq!(tabs.slots()[2].id, TabId(4));
        assert_eq!(tabs.displayed(3).id, TabId(5));
        Ok(())
    }
}
