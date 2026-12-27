use super::handout::FailingUnit;
use super::ledger::{Ledger, State};

/// What a ledger tells about how its job is doing.
#[derive(Debug)]
pub struct Condition {
    /// Rounds that started and did not end.
    pub open: Vec<OpenRound>,
    /// The latest round that ended; 0 before the first.
    pub last_ended: u64,
    pub last_check: Option<LastCheck>,
    /// Rounds in a row that left work waiting without anyone taking it.
    pub unclaimed: u64,
    /// When the item that waits the longest was found.
    pub oldest_pending: Option<u64>,
    pub failing: Vec<FailingUnit>,
}

#[derive(Debug, Clone, Copy)]
pub struct OpenRound {
    pub gen: u64,
    pub at: u64,
}

/// The round that was the last to save its end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LastCheck {
    pub at: u64,
    /// The code of its [`Exit`](super::Exit).
    pub exit: u8,
}

impl Ledger {
    pub fn condition(&self) -> Condition {
        let open = self.runs.open.iter();
        let done = self.runs.done.iter().map(|done| done.gen);
        let applied = self.scopes.known.values().map(|scope| scope.gen);
        let items = self.scopes.known.values().flat_map(|s| s.items.values());
        let pending = items.filter(|item| item.state == State::Pending);
        Condition {
            open: open
                .map(|(gen, run)| OpenRound {
                    gen: *gen,
                    at: run.at,
                })
                .collect(),
            // A round that ends late overwrites `done` with its older number.
            last_ended: done.chain(applied).max().unwrap_or(0),
            last_check: self.runs.done.as_ref().map(|done| LastCheck {
                at: done.end,
                exit: done.exit,
            }),
            unclaimed: self.runs.unclaimed,
            oldest_pending: pending.map(|item| item.first).min(),
            failing: self.failing(),
        }
    }
}
