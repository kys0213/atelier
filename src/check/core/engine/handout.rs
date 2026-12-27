use super::ledger::{AckResult, Item, Ledger, ScopeId, State};
use super::transitions::LEASE;
use serde_json::{Map, Value};

const DUE_LIMIT: usize = 10;

#[derive(Debug)]
pub struct Due {
    pub items: Vec<DueItem>,
    /// Items handed out earlier and not acknowledged yet.
    pub in_progress: usize,
    pub pending_remaining: usize,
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
        let in_progress = self.count(|state| matches!(state, State::Claimed { .. }));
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
        pending.sort_by(|(_, key, item), (_, other_key, other)| {
            (item.first, key).cmp(&(other.first, other_key))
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
        Due {
            items: items.collect(),
            in_progress,
            pending_remaining,
        }
    }

    /// Tells for each key whether it is in the ledger; those that are become done.
    pub fn ack(&mut self, keys: &[String], result: Option<AckResult>, now: u64) -> Vec<bool> {
        let mut known = Vec::with_capacity(keys.len());
        for key in keys {
            let mut scopes = self.scopes.known.values_mut();
            let item = scopes.find_map(|scope| scope.items.get_mut(key));
            known.push(item.is_some());
            if let Some(item) = item {
                item.finish(result.clone(), now);
            }
        }
        known
    }
}

impl Item {
    fn claim(&mut self, now: u64) {
        self.state = State::Claimed { at: now };
        self.tries = self.tries.saturating_add(1);
    }

    fn finish(&mut self, given: Option<AckResult>, now: u64) {
        self.state = match &self.state {
            State::Done { at, result } => {
                let raised = matches!(result, None | Some(AckResult::Checked)) && given.is_some();
                State::Done {
                    at: *at,
                    result: if raised { given } else { result.clone() },
                }
            }
            State::Pending | State::Claimed { .. } => State::Done {
                at: now,
                result: given,
            },
        };
    }
}
