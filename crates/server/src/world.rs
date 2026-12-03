//! The world until the runtime exists (Phase 2, task 2.5): logs every character handed over, drops its packet lines,
//! and completes every exit at once (it saves nothing).

use lobby::{
    ExitCompletion, InboundBatch, InboundReceiver, LinkId, WorldEntry, WorldExit, WorldGate, WorldLink, WorldRefused,
};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::task::{Wake, Waker};

/// The links of the characters in the stub world: the world's end of each inbound queue.
type Links = Mutex<HashMap<LinkId, InboundReceiver>>;

/// Takes every character in and logs it; the client then waits on a world that sends nothing.
#[derive(Debug, Default)]
pub struct StubWorld {
    links: Arc<Links>,
    next_link: AtomicU64,
}

/// Drains a link's queue as soon as lines arrive, so the client never floods it. Holds the links weakly: a queue holds
/// its waker, and the links hold the queue.
struct DropLines {
    links: Weak<Links>,
    link: LinkId,
}

impl Wake for DropLines {
    fn wake(self: Arc<Self>) {
        self.wake_by_ref();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        let Some(links) = self.links.upgrade() else {
            return;
        };
        let links = links.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(receiver) = links.get(&self.link) {
            let mut batch = InboundBatch::new();
            receiver.drain(&mut batch);
            tracing::trace!(link = %self.link, lines = batch.len(), "world (stub): lines dropped");
        }
    }
}

impl WorldGate for StubWorld {
    fn enter(&self, entry: WorldEntry) -> Result<WorldLink, WorldRefused> {
        let id = LinkId::new(self.next_link.fetch_add(1, Ordering::Relaxed) + 1);
        let wake = Waker::from(Arc::new(DropLines {
            links: Arc::downgrade(&self.links),
            link: id,
        }));
        let (link, receiver) = entry.link(id, wake);
        self.links
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(id, receiver);
        tracing::info!(
            account = %entry.account,
            character = %entry.character.id,
            name = entry.character.name.as_str(),
            channel = %entry.channel,
            "world (stub): character entered"
        );
        Ok(link)
    }

    fn leave(&self, exit: WorldExit, done: ExitCompletion) {
        self.links
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&exit.link);
        tracing::info!(
            account = %exit.account,
            character = %exit.character,
            channel = %exit.channel,
            "world (stub): character left"
        );
        // Nothing to save.
        done.complete();
    }
}
