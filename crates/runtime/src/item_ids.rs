//! Item numbers for the shards (D66, `docs/spec/items/instances.md` §5): the host reserves a block from the database's
//! sequence for each shard at the start and another when a shard asks (`Outbound::ItemIds`), and sends it to the
//! shard's inbox (`Inbound::ItemIds`), so a shard gives a new item a number the database accepts, at once.

use crate::host::Envelope;
use crate::hub::{Hub, ShardState};
use persistence::ItemRepository;
use shard::Inbound;
use std::sync::Arc;
use std::time::Duration;
use world::items::IdRun;

/// The longest wait between two tries of a reservation the database refused.
const MOST_WAIT: Duration = Duration::from_secs(5);

/// Reserves blocks of item numbers on the network runtime.
#[derive(Clone)]
pub(crate) struct ItemIdBlocks {
    repository: Arc<dyn ItemRepository>,
    runtime: tokio::runtime::Handle,
    hub: Arc<Hub>,
}

impl std::fmt::Debug for ItemIdBlocks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ItemIdBlocks")
    }
}

impl ItemIdBlocks {
    pub(crate) fn new(repository: Arc<dyn ItemRepository>, runtime: tokio::runtime::Handle, hub: Arc<Hub>) -> Self {
        Self {
            repository,
            runtime,
            hub,
        }
    }

    /// Whether the shard still takes item numbers: it runs, and the runtime does not stop.
    fn wanted(&self, shard: usize) -> bool {
        !self.hub.stopping()
            && self
                .hub
                .shards
                .get(shard)
                .is_some_and(|link| link.state() == ShardState::Running)
    }

    /// Reserves `count` numbers for `shard` and sends them to its inbox (which always takes them: one block per shard
    /// is asked for at a time). A failure of the database is tried again, waiting 0.1 s and doubling up to 5 s, until
    /// it succeeds or the shard stops: a shard without numbers refuses only the rules that make items, and asks for
    /// no other block until this one comes.
    pub(crate) fn reserve(&self, shard: usize, count: u32) {
        let blocks = self.clone();
        self.runtime.spawn(async move {
            let mut wait = Duration::from_millis(100);
            loop {
                match blocks.repository.reserve_item_ids(count).await {
                    Ok(runs) => {
                        let runs: Box<[IdRun]> = runs
                            .into_iter()
                            .map(|run| IdRun {
                                first: run.first.get(),
                                count: run.count,
                            })
                            .collect();
                        if blocks
                            .hub
                            .send(shard, Envelope::Message(Inbound::ItemIds { runs }))
                            .is_err()
                        {
                            tracing::debug!(shard, "the shard ended before its item numbers came");
                        }
                        return;
                    }
                    Err(error) => {
                        tracing::warn!(shard, %error, ?wait, "reserving item numbers failed; trying again");
                        tokio::time::sleep(wait).await;
                        wait = (wait * 2).min(MOST_WAIT);
                        if !blocks.wanted(shard) {
                            return;
                        }
                    }
                }
            }
        });
    }
}
