//! Pure state transitions of the ledger. Callers pass the time and do the I/O.

mod ledger;
mod transitions;

pub use ledger::{Ledger, ScopeId};
pub use transitions::{
    BaselineMark, Class, CommitReport, Failure, Found, Outcome, Scan, Ticket, TicketScope,
    UnknownRound, Verdict,
};
