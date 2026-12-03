//! The inbound queue of a session in the world (`docs/spec/connection/sessions.md` §5): order, one wake per burst,
//! the limit and its boundary, bounded and reused buffers, closing from either end.

use lobby::inbound::inbound_queue;
use lobby::{INBOUND_KEEP, InboundBatch, InboundError, LINE_COST};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::task::{Wake, Waker};

/// A waker that counts its wakes.
#[derive(Default)]
struct Wakes(AtomicUsize);

impl Wake for Wakes {
    fn wake(self: Arc<Self>) {
        self.wake_by_ref();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

impl Wakes {
    fn count(&self) -> usize {
        self.0.load(Ordering::SeqCst)
    }
}

fn counting() -> (Arc<Wakes>, Waker) {
    let wakes = Arc::new(Wakes::default());
    let waker = Waker::from(Arc::clone(&wakes));
    (wakes, waker)
}

fn lines(batch: &InboundBatch) -> Vec<&str> {
    batch.lines().collect()
}

#[test]
fn lines_come_out_in_order_in_one_batch_per_drain() {
    let (_, waker) = counting();
    let (sender, receiver) = inbound_queue(1024, waker);
    let mut batch = InboundBatch::new();
    receiver.drain(&mut batch);
    assert!(batch.is_empty());

    for line in ["walk 10 12 1 11", "", "say héllo wörld", "0"] {
        sender.push(line).unwrap();
    }
    receiver.drain(&mut batch);
    assert_eq!(lines(&batch), ["walk 10 12 1 11", "", "say héllo wörld", "0"]);
    assert_eq!(batch.len(), 4);

    // A drain drops the batch's old lines.
    sender.push("preq").unwrap();
    receiver.drain(&mut batch);
    assert_eq!(lines(&batch), ["preq"]);
    receiver.drain(&mut batch);
    assert!(batch.is_empty());
}

#[test]
fn the_world_is_woken_once_per_burst() {
    let (wakes, waker) = counting();
    let (sender, receiver) = inbound_queue(1024, waker);
    let mut batch = InboundBatch::new();
    assert_eq!(wakes.count(), 0);
    sender.push("a").unwrap();
    sender.push("b").unwrap();
    sender.push("c").unwrap();
    assert_eq!(wakes.count(), 1, "only the first line of an empty queue wakes");

    receiver.drain(&mut batch);
    assert_eq!(wakes.count(), 1);
    sender.push("d").unwrap();
    assert_eq!(wakes.count(), 2, "the queue was empty again");
    // A drain of an empty queue changes nothing; the next line wakes once more after the drain that took `d`.
    receiver.drain(&mut batch);
    receiver.drain(&mut batch);
    sender.push("e").unwrap();
    sender.push("f").unwrap();
    assert_eq!(wakes.count(), 3);
}

#[test]
fn the_limit_counts_each_line_with_its_cost_and_a_flood_closes_the_queue() {
    // Three lines of six bytes cost 3 × (6 + 4) = 30.
    let line = "abcdef";
    let cost = line.len() + LINE_COST;
    for (limit, accepted) in [(3 * cost, 3), (3 * cost - 1, 2), (cost, 1), (cost - 1, 0)] {
        let (_, waker) = counting();
        let (sender, receiver) = inbound_queue(limit, waker);
        for _ in 0..accepted {
            sender.push(line).unwrap();
        }
        assert_eq!(sender.push(line), Err(InboundError::Flooded), "limit {limit}");
        assert!(receiver.is_closed());
        // Closed for good, and what was queued is dropped: the connection ends.
        assert_eq!(sender.push(""), Err(InboundError::Closed));
        let mut batch = InboundBatch::new();
        receiver.drain(&mut batch);
        assert!(batch.is_empty());
    }

    // An empty line costs its line end.
    let (_, waker) = counting();
    let (sender, _receiver) = inbound_queue(2 * LINE_COST, waker);
    sender.push("").unwrap();
    sender.push("").unwrap();
    assert_eq!(sender.push(""), Err(InboundError::Flooded));
}

#[test]
fn draining_frees_room_under_the_limit() {
    let (_, waker) = counting();
    let limit = 2 * (4 + LINE_COST);
    let (sender, receiver) = inbound_queue(limit, waker);
    let mut batch = InboundBatch::new();
    for _ in 0..10 {
        sender.push("move").unwrap();
        sender.push("move").unwrap();
        receiver.drain(&mut batch);
        assert_eq!(batch.cost(), limit);
    }
}

#[test]
fn buffers_stay_within_the_limit_and_are_reused_when_warm() {
    let (_, waker) = counting();
    let limit = 8 * 1024;
    let (sender, receiver) = inbound_queue(limit, waker);
    let mut batch = InboundBatch::new();
    // Many short lines up to the limit, then one long line: neither buffer ever grows past the limit (text bytes and
    // line ends each at most the limit).
    for _ in 0..limit / (1 + LINE_COST) {
        sender.push("x").unwrap();
        assert!(receiver.held() <= 2 * limit, "{}", receiver.held());
    }
    receiver.drain(&mut batch);
    let long = "y".repeat(limit - LINE_COST);
    sender.push(&long).unwrap();
    assert!(receiver.held() <= 2 * limit, "{}", receiver.held());

    // Warm: the same traffic again and again keeps both buffers as they are (nothing is allocated).
    receiver.drain(&mut batch);
    let step = |batch: &mut InboundBatch| {
        for _ in 0..20 {
            sender.push("walk 10 12 1 11").unwrap();
        }
        receiver.drain(batch);
    };
    step(&mut batch);
    step(&mut batch);
    // The two buffers trade places at each drain.
    let held = |batch: &InboundBatch| {
        let (queue, world) = (receiver.held(), batch.held());
        (queue.min(world), queue.max(world))
    };
    let warm = held(&batch);
    for _ in 0..100 {
        step(&mut batch);
        assert_eq!(held(&batch), warm);
    }
}

#[test]
fn a_burst_grows_the_buffers_and_quiet_shrinks_them_back() {
    let (_, waker) = counting();
    let (sender, receiver) = inbound_queue(64 * 1024, waker);
    let mut batch = InboundBatch::new();
    let line = "z".repeat(100);
    for _ in 0..200 {
        sender.push(&line).unwrap();
    }
    receiver.drain(&mut batch);
    assert!(batch.held() > 16 * 1024);
    // Two quiet drains hand both buffers back through the queue, which shrinks them.
    for _ in 0..2 {
        sender.push("0").unwrap();
        receiver.drain(&mut batch);
    }
    assert!(receiver.held() <= 2 * INBOUND_KEEP, "{}", receiver.held());
    assert!(batch.held() <= 2 * INBOUND_KEEP, "{}", batch.held());
}

#[test]
fn either_end_closes_the_queue() {
    let (_, waker) = counting();
    let (sender, receiver) = inbound_queue(1024, waker);
    sender.push("a").unwrap();
    receiver.close();
    assert_eq!(sender.push("b"), Err(InboundError::Closed));

    let (_, waker) = counting();
    let (sender, receiver) = inbound_queue(1024, waker);
    drop(receiver);
    assert_eq!(sender.push("a"), Err(InboundError::Closed));

    let (_, waker) = counting();
    let (sender, receiver) = inbound_queue(1024, waker);
    assert!(!receiver.is_closed());
    drop(sender);
    assert!(receiver.is_closed());
}
