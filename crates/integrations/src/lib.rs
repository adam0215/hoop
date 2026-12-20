//! Blocking local integrations. Keep one client on a background worker so a
//! resumed session can finish its turn after the start acknowledgement.
mod codex;
mod transport;
pub use codex::Codex;

pub trait Integration: Send {
    fn recent(&mut self, limit: usize) -> Result<Vec<Thread>, Error>;
    fn read(&mut self, id: &str) -> Result<Thread, Error>;
    fn send(&mut self, id: &str, text: &str) -> Result<Receipt, Error>;
}

#[derive(Debug, PartialEq, Eq)]
pub enum Receipt {
    Started(String),
    Queued(String),
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Thread {
    pub id: String,
    pub name: String,
    pub updated: i64,
    pub status: Status,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Ready,
    Busy,
    SignedOut,
    Unavailable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Offline,
    Timeout,
    Missing,
    Busy,
    SignedOut,
    Unsupported,
    ActiveWriter,
    Rejected,
    Unconfirmed,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Offline => "Codex is offline. Check that the Codex CLI is installed.",
            Self::Timeout => "Codex took too long to respond.",
            Self::Missing => "This thread is no longer available.",
            Self::Busy => "The thread is busy. Wait for the current turn to finish.",
            Self::SignedOut => "Sign in to Codex to send feedback.",
            Self::Unsupported => "This Codex session does not support messaging.",
            Self::ActiveWriter => {
                "Another Codex session owns this thread. Update Codex to enable queued messages."
            }
            Self::Rejected => "Codex declined the request.",
            Self::Unconfirmed => "Delivery unknown. Check the thread before retrying.",
        })
    }
}
impl std::error::Error for Error {}
