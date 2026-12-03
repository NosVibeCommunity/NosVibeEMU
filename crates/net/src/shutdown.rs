//! Graceful shutdown: one signal every listener and connection watches, and a count of the connections still open.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;
use tokio::sync::{Notify, watch};

/// The owner's side: starts the shutdown and waits until every tracked task has finished.
#[derive(Debug)]
pub struct Shutdown {
    trigger: watch::Sender<bool>,
    tasks: Arc<Tasks>,
}

/// The side every listener and connection holds: whether the shutdown has started, and a way to wait for it.
#[derive(Debug, Clone)]
pub struct ShutdownSignal {
    started: watch::Receiver<bool>,
    tasks: Arc<Tasks>,
}

/// Held by a task the shutdown waits for; dropping it counts the task as finished.
#[derive(Debug)]
pub struct TaskGuard {
    tasks: Arc<Tasks>,
}

#[derive(Debug, Default)]
struct Tasks {
    running: AtomicUsize,
    finished: Notify,
}

impl Shutdown {
    /// A new shutdown, not started.
    #[must_use]
    pub fn new() -> Self {
        let (trigger, _) = watch::channel(false);
        Self {
            trigger,
            tasks: Arc::default(),
        }
    }

    /// The signal to hand to listeners and connections.
    #[must_use]
    pub fn signal(&self) -> ShutdownSignal {
        ShutdownSignal {
            started: self.trigger.subscribe(),
            tasks: Arc::clone(&self.tasks),
        }
    }

    /// Starts the shutdown: listeners stop accepting, connections finish what they are doing and close.
    pub fn start(&self) {
        self.trigger.send_replace(true);
    }

    /// How many tracked tasks are still running.
    #[must_use]
    pub fn running(&self) -> usize {
        self.tasks.running.load(Ordering::Acquire)
    }

    /// Waits until every tracked task has finished, or `limit` has passed. Returns whether they all finished.
    pub async fn drained(&self, limit: Duration) -> bool {
        tokio::time::timeout(limit, async {
            loop {
                let finished = self.tasks.finished.notified();
                let mut finished = std::pin::pin!(finished);
                finished.as_mut().enable();
                if self.running() == 0 {
                    return;
                }
                finished.await;
            }
        })
        .await
        .is_ok()
    }
}

impl Default for Shutdown {
    fn default() -> Self {
        Self::new()
    }
}

impl ShutdownSignal {
    /// Whether the shutdown has started.
    #[must_use]
    pub fn is_started(&self) -> bool {
        *self.started.borrow()
    }

    /// Resolves once the shutdown has started (at once if it has).
    pub async fn started(&mut self) {
        // An error means the owner is gone, which is a shutdown too.
        let _ = self.started.wait_for(|started| *started).await;
    }

    /// Counts a task the shutdown waits for, until the guard is dropped.
    #[must_use]
    pub fn track(&self) -> TaskGuard {
        self.tasks.running.fetch_add(1, Ordering::AcqRel);
        TaskGuard {
            tasks: Arc::clone(&self.tasks),
        }
    }
}

impl Drop for TaskGuard {
    fn drop(&mut self) {
        if self.tasks.running.fetch_sub(1, Ordering::AcqRel) == 1 {
            self.tasks.finished.notify_waiters();
        }
    }
}
