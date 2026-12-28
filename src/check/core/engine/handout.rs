use super::code::Class;
use super::ledger::{AckResult, Item, Ledger, ScopeId, State};
use super::transitions::{lease_ended, LEASE};
use serde_json::{Map, Value};

const DUE_LIMIT: usize = 10;

#[derive(Debug)]
pub struct Due {
    pub at: u64,
    pub items: Vec<DueItem>,
    /// Items handed out earlier, not acknowledged and still in their lease.
    pub in_progress: usize,
    /// Items whose lease ended and that no scan has found again.
    pub lease_expired: usize,
    pub pending_remaining: usize,
    /// Units whose last scan failed.
    pub failing: Vec<FailingUnit>,
}

#[derive(Debug)]
pub struct FailingUnit {
    pub scope: ScopeId,
    pub code: String,
    pub class: Class,
    pub since: u64,
    pub consecutive: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Acked {
    /// The item is done, with the result that the ledger has now.
    Done(Option<AckResult>),
    UnknownKey,
}

#[derive(Debug)]
pub struct DueItem {
    pub key: String,
    pub scope: ScopeId,
    pub attempt: u32,
    pub observed_at: u64,
    pub lease_expires_at: u64,
    pub facts: Map<String, Value>,
    pub untrusted: Map<String, Value>,
    pub truncated: Vec<String>,
}

impl Ledger {
    pub fn claim(&mut self, now: u64) -> Due {
        self.runs.unclaimed = 0;
        let claimed = |ended| {
            self.count(
                |state| matches!(state, State::Claimed { at } if lease_ended(*at, now) == ended),
            )
        };
        let (in_progress, lease_expired) = (claimed(false), claimed(true));
        let mut pending: Vec<_> = self
            .scopes
            .known
            .iter_mut()
            .flat_map(|(id, scope)| {
                scope
                    .items
                    .iter_mut()
                    .map(move |(key, item)| (id, key, item))
            })
            .filter(|(_, _, item)| item.state == State::Pending)
            .collect();
        pending.sort_by(|(id, key, item), (other_id, other_key, other)| {
            item.turn(id, key).cmp(&other.turn(other_id, other_key))
        });
        let pending_remaining = pending.len().saturating_sub(DUE_LIMIT);
        let items = pending.into_iter().take(DUE_LIMIT);
        let items = items.map(|(id, key, item)| {
            item.claim(now);
            DueItem {
                key: key.clone(),
                scope: id.clone(),
                attempt: item.tries,
                observed_at: item.seen,
                lease_expires_at: now + LEASE,
                facts: item.content.facts.clone(),
                untrusted: item.content.untrusted.clone(),
                truncated: item.content.truncated.clone(),
            }
        });
        let items = items.collect();
        Due {
            at: now,
            items,
            in_progress,
            lease_expired,
            pending_remaining,
            failing: self.failing(),
        }
    }

    pub(super) fn failing(&self) -> Vec<FailingUnit> {
        let scopes = self.scopes.known.iter();
        let failing = scopes.filter_map(|(id, scope)| {
            let fail = scope.fail.as_ref()?;
            Some(FailingUnit {
                scope: id.clone(),
                code: fail.code.clone(),
                class: fail.class.known(),
                since: fail.since,
                consecutive: fail.count,
            })
        });
        failing.collect()
    }

    /// Every known item becomes done, whatever its state.
    pub fn ack(&mut self, keys: &[String], result: Option<AckResult>, now: u64) -> Vec<Acked> {
        let mut acked = Vec::with_capacity(keys.len());
        for key in keys {
            let mut scopes = self.scopes.known.values_mut();
            let item = scopes.find_map(|scope| scope.items.get_mut(key));
            acked.push(match item {
                Some(item) => Acked::Done(item.finish(result.clone(), now)),
                None => Acked::UnknownKey,
            });
        }
        acked
    }
}

impl Item {
    fn claim(&mut self, now: u64) {
        self.state = State::Claimed { at: now };
        self.tries = self.tries.saturating_add(1);
    }

    /// Returns the result that stays. `Acted` is not lowered.
    fn finish(&mut self, given: Option<AckResult>, now: u64) -> Option<AckResult> {
        let (at, result) = match &self.state {
            State::Done { at, result } => {
                let raised = matches!(result, None | Some(AckResult::Checked)) && given.is_some();
                (*at, if raised { given } else { result.clone() })
            }
            State::Pending | State::Claimed { .. } => (now, given),
        };
        self.state = State::Done {
            at,
            result: result.clone(),
        };
        result
    }
}
