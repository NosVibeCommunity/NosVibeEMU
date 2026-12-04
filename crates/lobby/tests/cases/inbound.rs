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
    // Many short lines up to the limit, then one long line: the buffers together never hold more than the limit.
    for _ in 0..limit / (1 + LINE_COST) {
        sender.push("x").unwrap();
        assert!(receiver.held() <= limit, "{}", receiver.held());
    }
    receiver.drain(&mut batch);
    let long = "y".repeat(limit - LINE_COST);
    sender.push(&long).unwrap();
    assert!(receiver.held() <= limit, "{}", receiver.held());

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
    assert!(receiver.held() <= INBOUND_KEEP, "{}", receiver.held());
    assert!(batch.held() <= INBOUND_KEEP, "{}", batch.held());
}

/// Council round 1 of Phase 2: text and line ends grew against separate budgets, so a buffer reused across bursts of
/// different shapes (many empty lines, then long ones) held its line ends of one burst and the text of the next: up to
/// twice the limit. Every batch holds at most the limit, text and line ends together.
#[test]
fn a_batch_never_holds_more_than_the_limit_whatever_the_bursts() {
    for limit in [64, 1024, 8 * 1024] {
        let (_, waker) = counting();
        let (sender, receiver) = inbound_queue(limit, waker);
        let mut batch = InboundBatch::new();
        let long = "y".repeat(limit / 2);
        let mid = "m".repeat(limit / 16);
        let shapes = ["", long.as_str(), "x", mid.as_str()];
        // Bursts of every shape, each filling the queue as far as it goes, in orders that hand each buffer a shape it
        // did not have before.
        for round in 0..8 {
            for shape in shapes.iter().cycle().skip(round).take(shapes.len()) {
                let mut cost = 0;
                while cost + shape.len() + LINE_COST <= limit {
                    sender.push(shape).unwrap();
                    cost += shape.len() + LINE_COST;
                    assert!(receiver.held() <= limit, "limit {limit}: {}", receiver.held());
                }
                receiver.drain(&mut batch);
                assert_eq!(batch.cost(), cost);
                assert!(batch.held() <= limit, "limit {limit}: {}", batch.held());
                assert!(receiver.held() <= limit, "limit {limit}: {}", receiver.held());
            }
        }
    }
}

/// Council round 1 of Phase 2: the drain decided a burst was over by its text alone, so a burst of empty or very short
/// lines (little text, many line ends) shrank the line ends handed back at every drain, and they grew again at the
/// next burst. The decision follows the batch's cost.
#[test]
fn a_burst_of_short_lines_keeps_its_buffers_while_it_lasts() {
    let (_, waker) = counting();
    let (sender, receiver) = inbound_queue(64 * 1024, waker);
    let mut batch = InboundBatch::new();
    let lines = 500;
    for step in 0..10 {
        for _ in 0..lines {
            sender.push("").unwrap();
        }
        receiver.drain(&mut batch);
        assert_eq!(batch.cost(), lines * LINE_COST);
        if step >= 2 {
            assert!(receiver.held() >= lines * LINE_COST, "step {step}: {}", receiver.held());
        }
    }
}

/// Council round 3 of Phase 2: the drain decided a burst was over by the batch's whole cost, so a burst of 100
/// one-byte lines (500 bytes, under half of [`INBOUND_KEEP`]) counted as quiet: the line ends handed back were cut to
/// the kept 64 at every drain and grew again at the next burst, one allocation per burst. Each buffer shrinks only
/// when the batch used little of that buffer: repeated bursts allocate nothing after the first.
#[test]
fn repeated_bursts_of_short_lines_allocate_nothing_after_the_first() {
    for (count, line) in [(100, "x"), (100, ""), (40, "walk 1 2 3 4 5 6 7 8"), (200, "")] {
        let (_, waker) = counting();
        let (sender, receiver) = inbound_queue(64 * 1024, waker);
        let mut batch = InboundBatch::new();
        let burst = |batch: &mut InboundBatch| {
            for _ in 0..count {
                sender.push(line).unwrap();
            }
            receiver.drain(batch);
            assert_eq!(batch.len(), count);
        };
        // The two buffers trade places at each drain: both have grown after two bursts. A buffer cut at a drain grows
        // back to the same size at the next burst, so the buffer the queue keeps is checked right after each drain:
        // as large as the one the burst filled, every time.
        burst(&mut batch);
        burst(&mut batch);
        let warm = batch.held();
        for step in 0..20 {
            burst(&mut batch);
            assert_eq!(
                (receiver.held(), batch.held()),
                (warm, warm),
                "{count} × {line:?}, burst {step}"
            );
        }
    }
}

/// Council round 1 of Phase 2: dropping the connection's end discarded the lines it had accepted, so a final `walk`
/// before a disconnect was lost. The connection's end seals the queue: what it accepted is still drained, and the
/// world learns that no line follows.
#[test]
fn the_connections_end_seals_the_queue_and_its_lines_are_still_read() {
    let (wakes, waker) = counting();
    let (sender, receiver) = inbound_queue(1024, waker);
    sender.push("walk 1 2 3 11").unwrap();
    sender.push("say bye").unwrap();
    assert!(!receiver.is_sealed());
    drop(sender);
    assert!(receiver.is_sealed());
    assert!(!receiver.is_closed());
    let mut batch = InboundBatch::new();
    receiver.drain(&mut batch);
    assert_eq!(lines(&batch), ["walk 1 2 3 11", "say bye"]);
    receiver.drain(&mut batch);
    assert!(batch.is_empty());
    assert!(receiver.is_sealed());
    assert_eq!(wakes.count(), 1);

    // A flood or the world's close drops what was queued: the connection ends because of it.
    let (_, waker) = counting();
    let (sender, receiver) = inbound_queue(2 * (1 + LINE_COST), waker);
    sender.push("a").unwrap();
    sender.push("b").unwrap();
    assert_eq!(sender.push("c"), Err(InboundError::Flooded));
    drop(sender);
    assert!(receiver.is_closed());
    receiver.drain(&mut batch);
    assert!(batch.is_empty());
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

    // The connection's end seals it rather than closing it: no line follows, but none is lost.
    let (_, waker) = counting();
    let (sender, receiver) = inbound_queue(1024, waker);
    assert!(!receiver.is_closed());
    drop(sender);
    assert!(!receiver.is_closed());
    assert!(receiver.is_sealed());
}
