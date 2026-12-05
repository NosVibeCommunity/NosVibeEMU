//! The block of the starting items a production commit removes (`docs/spec/content/reload.md` §2, "Removed items";
//! PR #12 P3). A new character is made in the lobby from the content's `start.items` and stored without passing
//! through a shard, so the shards' block ([`shard::Inbound::ItemBlock`]) does not reach it. Each creation holds a
//! [`StartHold`] from the moment it reads its starting items to the moment it is stored; the removal blocks the items,
//! waits for the creations that read theirs before the block, and only then counts the stored instances: a creation
//! is stored before that count, or reads its items under the block and is refused when one of them is blocked.

use ids::ItemVnum;
use persistence::NewItem;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use tokio::sync::Notify;

/// See the module documentation.
#[derive(Debug, Default)]
pub(crate) struct StartBlock {
    state: Mutex<State>,
    /// Woken when a hold ends.
    ended: Notify,
}

#[derive(Debug, Default)]
struct State {
    /// The items blocked now (empty: none).
    blocked: Box<[ItemVnum]>,
    /// Raised by each block: a hold taken before it has a lower one. It is the reload's generation, also of its shards'
    /// block (`Inbound::ItemBlock`, PR #12 Q1).
    generation: u64,
    /// The holds not ended, by the generation they were taken in.
    holds: BTreeMap<u64, usize>,
}

/// A creation's hold: the removal of its starting items waits until it is dropped (once the character is stored, or
/// its creation refused).
#[derive(Debug)]
pub(crate) struct StartHold {
    block: Arc<StartBlock>,
    generation: u64,
}

impl Drop for StartHold {
    fn drop(&mut self) {
        let mut state = self.block.state();
        if let Some(count) = state.holds.get_mut(&self.generation) {
            *count -= 1;
            if *count == 0 {
                state.holds.remove(&self.generation);
            }
        }
        drop(state);
        self.block.ended.notify_waiters();
    }
}

impl StartBlock {
    /// Nothing panics while holding the lock.
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The starting items of a new character as `read` reads them from the content the world runs now, with the
    /// creation's hold, read and taken at once under the lock: a block or a lift (after the commit switched the
    /// version) is before or after both.
    ///
    /// # Errors
    /// What `read` refuses, or that one of the items is blocked now (a removal of its definition is being committed:
    /// the creation is tried again once it is committed or refused).
    pub(crate) fn hold<F>(self: &Arc<Self>, read: F) -> Result<(Vec<NewItem>, StartHold), &'static str>
    where
        F: FnOnce() -> Result<Vec<NewItem>, &'static str>,
    {
        let mut state = self.state();
        let items = read()?;
        if items.iter().any(|item| state.blocked.contains(&item.values.vnum)) {
            return Err("a content change removes a starting item now; try again");
        }
        let generation = state.generation;
        *state.holds.entry(generation).or_default() += 1;
        Ok((
            items,
            StartHold {
                block: Arc::clone(self),
                generation,
            },
        ))
    }

    /// Blocks `vnums` now: the generation of this block, higher than any before it (the reload's, which its shards'
    /// block and lift carry too).
    pub(crate) fn block(&self, vnums: &[ItemVnum]) -> u64 {
        let mut state = self.state();
        state.blocked = vnums.into();
        state.generation += 1;
        state.generation
    }

    /// Waits, until `deadline`, for the creations that held their items before the block of `generation`: whether
    /// every one of them ended (was stored, or refused).
    pub(crate) async fn creations_ended(&self, generation: u64, deadline: tokio::time::Instant) -> bool {
        loop {
            let ended = self.ended.notified();
            tokio::pin!(ended);
            // Registered before the look: an end between the look and the wait wakes it.
            ended.as_mut().enable();
            if self.state().holds.range(..generation).next().is_none() {
                return true;
            }
            if tokio::time::timeout_at(deadline, ended).await.is_err() {
                return self.state().holds.range(..generation).next().is_none();
            }
        }
    }

    /// Lifts the block of `generation`: once the commit switched the world's version (whose starting items name no
    /// removed item), or when it is refused or abandoned. A later block stays (PR #12 Q1).
    pub(crate) fn lift(&self, generation: u64) {
        let mut state = self.state();
        if state.generation == generation {
            state.blocked = Box::default();
        }
    }
}
