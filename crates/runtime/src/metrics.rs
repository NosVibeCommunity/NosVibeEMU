//! [`StepMetrics`]: how long a shard thread's steps take (`docs/spec/toolkit/budgets.md`, "Step time").
//!
//! A step is everything the thread does between two waits on its inbox: the messages it handles (at most the
//! budget), the timers and ticks that are due, the flush of the output and what the step asked of the host. The time
//! waiting for a message is not part of it. Recording is a histogram increment and a copy of the shard's counters:
//! nothing is allocated.
//!
//! `metrics` runs inside a step (a message of the inbox): it reports the shard's counters as they were at the end of
//! the last completed step, the same boundary as the histogram's, so a step still running (its packets counted, its
//! time not yet) cannot make a sample look complete without its time. *Council K11.*

use shard::ShardStats;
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
    /// The shard's counters (since its start) at the end of the last completed step; kept across a reset.
    pub(crate) completed: ShardStats,
}

impl StepMetrics {
    pub(crate) fn new() -> Self {
        Self {
            steps: Histogram::new(),
            messages: 0,
            busiest: 0,
            since: Instant::now(),
            completed: ShardStats::default(),
        }
    }

    /// One step that took `took` and handled `messages` inbox messages; `stats` are the shard's counters at its end.
    pub(crate) fn step(&mut self, took: Duration, messages: u64, stats: ShardStats) {
        self.steps.record(took);
        self.messages += messages;
        self.busiest = self.busiest.max(messages);
        self.completed = stats;
    }

    /// Starts counting the steps again from now (the shard's counters run since its start).
    pub(crate) fn reset(&mut self) {
        let completed = self.completed;
        *self = Self::new();
        self.completed = completed;
    }
}
