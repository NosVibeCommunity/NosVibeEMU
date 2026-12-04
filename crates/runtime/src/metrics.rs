//! [`StepMetrics`]: how long a shard thread's steps take (`docs/spec/toolkit/budgets.md`, "Step time").
//!
//! A step is everything the thread does between two waits on its inbox: the messages it handles (at most the
//! budget), the timers and ticks that are due, the flush of the output and what the step asked of the host. The time
//! waiting for a message is not part of it. Recording is a histogram increment: nothing is allocated.

use std::time::{Duration, Instant};
use telemetry::Histogram;

/// The step times of one shard thread since the last reset.
#[derive(Clone, Debug)]
pub(crate) struct StepMetrics {
    /// The duration of each step.
    pub(crate) steps: Histogram,
    /// Inbox messages handled.
    pub(crate) messages: u64,
    /// The most messages one step handled.
    pub(crate) busiest: u64,
    /// When the counting started (the thread's start, or the last reset).
    pub(crate) since: Instant,
}

impl StepMetrics {
    pub(crate) fn new() -> Self {
        Self {
            steps: Histogram::new(),
            messages: 0,
            busiest: 0,
            since: Instant::now(),
        }
    }

    /// One step that took `took` and handled `messages` inbox messages.
    pub(crate) fn step(&mut self, took: Duration, messages: u64) {
        self.steps.record(took);
        self.messages += messages;
        self.busiest = self.busiest.max(messages);
    }

    /// Starts counting again from now.
    pub(crate) fn reset(&mut self) {
        *self = Self::new();
    }
}
