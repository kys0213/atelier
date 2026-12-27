//! The ledger with its pure state transitions, and the round that runs them on
//! the file.

mod clock;
mod exit;
mod handout;
mod ledger;
mod round;
mod transitions;

pub use clock::{Clock, Deadline, SystemClock};
pub use exit::{AllRead, Exit};
pub use handout::{Due, DueItem};
pub use ledger::{AckResult, Ledger, ScopeId};
pub use round::{LedgerError, Round, Runner};
pub use transitions::{
    BaselineMark, Class, CommitReport, Failure, Found, Outcome, Scan, Ticket, TicketScope,
    UnknownRound, Verdict,
};
