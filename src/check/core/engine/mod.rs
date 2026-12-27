//! Pure state transitions of the ledger. Callers pass the time and do the I/O.

mod exit;
mod handout;
mod ledger;
mod transitions;

pub use exit::{AllRead, Exit};
pub use handout::{Due, DueItem};
pub use ledger::{AckResult, Ledger, ScopeId};
pub use transitions::{
    BaselineMark, Class, CommitReport, Failure, Found, Outcome, Scan, Ticket, TicketScope,
    UnknownRound, Verdict,
};
