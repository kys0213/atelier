use super::ledger::ScopeId;
use super::transitions::{Outcome, TicketScope, Verdict};
use std::collections::BTreeMap;

/// How a `check` command ends. Only [`Exit::of_round`] gives "no change", and
/// only for a [`Verdict::Quiet`], which holds an [`AllRead`].
///
/// ```
/// use atelier::check::core::engine::{Exit, Verdict};
/// assert_eq!(Exit::of_round(&Verdict::Failed), Exit::FAILED);
/// ```
/// ```compile_fail
/// use atelier::check::core::engine::Exit;
/// let no_change = Exit { code: 1, is_told: false };
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Exit {
    code: u8,
    is_told: bool,
}

impl Exit {
    /// A finished command; for a round, items wait to be handed out.
    pub const OK: Exit = Exit::new(0);
    pub const USAGE: Exit = Exit::new(2);
    pub const BAD_CONFIG: Exit = Exit::new(3);
    pub const LEDGER: Exit = Exit::new(4);
    pub const FAILED: Exit = Exit::new(5);

    const fn new(code: u8) -> Self {
        let is_told = false;
        Exit { code, is_told }
    }

    pub fn of_round(verdict: &Verdict) -> Exit {
        match verdict {
            Verdict::Pending => Exit::OK,
            Verdict::Quiet(AllRead(())) => Exit::new(1),
            Verdict::ChecksSkipped { told } => Exit {
                is_told: *told,
                ..Exit::BAD_CONFIG
            },
            Verdict::Failed => Exit::FAILED,
        }
    }

    pub fn code(self) -> u8 {
        self.code
    }

    pub fn is_failure(self) -> bool {
        self.code > 1
    }

    /// Whether someone has already taken the items about this failure.
    pub fn is_told(self) -> bool {
        self.is_told
    }

    /// The end of a command whose answer did not reach its reader.
    pub fn without_answer(self) -> Exit {
        if self.is_failure() {
            self
        } else {
            Exit::FAILED
        }
    }
}

/// Proof that a round had scopes and read every one to the end. No other
/// module can make one.
///
/// ```
/// use atelier::check::core::engine::{AllRead, Verdict};
/// fn quiet(proof: AllRead) -> Verdict {
///     Verdict::Quiet(proof)
/// }
/// ```
/// ```compile_fail
/// use atelier::check::core::engine::{AllRead, Verdict};
/// let quiet = Verdict::Quiet(AllRead(()));
/// ```
#[derive(Debug, PartialEq, Eq)]
pub struct AllRead(());

impl AllRead {
    pub(super) fn prove(
        scopes: &[TicketScope],
        outcomes: &BTreeMap<ScopeId, Outcome>,
    ) -> Option<Self> {
        let read =
            |scope: &TicketScope| matches!(outcomes.get(scope.id()), Some(Outcome::Complete(_)));
        (!scopes.is_empty() && scopes.iter().all(read)).then_some(AllRead(()))
    }
}
