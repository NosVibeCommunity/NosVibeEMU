//! The log's recent lines (`wait.log`, `docs/spec/toolkit/commands.md`, "Logs").

use server::logs::{LOG_LINES, LOG_WAITERS, LogRing, TooManyWaiters};
use tokio::sync::oneshot;
use tracing::Level;
use tracing_subscriber::layer::SubscriberExt;

#[test]
fn lines_are_numbered_bounded_and_waited_for() {
    let ring = LogRing::new();
    for n in 0..LOG_LINES + 5 {
        ring.record(Level::INFO, "test", &format!("line {n}"));
    }
    assert_eq!(ring.last(), (LOG_LINES + 5) as u64);
    // The oldest five are gone.
    let (reply, mut answer) = oneshot::channel();
    ring.wait("line 4", 0, reply).unwrap();
    assert_eq!(answer.try_recv().unwrap().text.as_ref(), "line 40");
    let (reply, mut answer) = oneshot::channel();
    ring.wait("line 3 ", 0, reply).unwrap();
    assert!(answer.try_recv().is_err());

    // A line after the wait answers it; one before its number does not.
    let last = ring.last();
    let (reply, mut answer) = oneshot::channel();
    ring.wait("ready", last, reply).unwrap();
    ring.record(Level::WARN, "test", "not yet");
    assert!(answer.try_recv().is_err());
    ring.record(Level::WARN, "test", "the world is ready");
    let line = answer.try_recv().unwrap();
    assert_eq!((line.seq, line.level), (last + 2, Level::WARN));

    // The level and the target are part of the line (commands.md §11; PR #6 review): a wait for `WARN` or for a
    // module answers a line whose message does not hold the word.
    let last = ring.last();
    let (reply, mut by_level) = oneshot::channel();
    ring.wait("WARN", last, reply).unwrap();
    let (reply, mut by_target) = oneshot::channel();
    ring.wait("runtime::host", last, reply).unwrap();
    ring.record(Level::INFO, "runtime::host", "a step");
    assert!(by_level.try_recv().is_err());
    assert_eq!(by_target.try_recv().unwrap().seq, last + 1);
    ring.record(Level::WARN, "net", "a slow reader");
    assert_eq!(by_level.try_recv().unwrap().seq, last + 2);
    let (reply, mut kept) = oneshot::channel();
    ring.wait("WARN", 0, reply).unwrap();
    let kept = kept.try_recv().unwrap();
    assert_eq!(
        (kept.level, kept.text.as_ref()),
        (Level::WARN, "not yet"),
        "a kept line matches by its level too"
    );
}

#[test]
fn waits_are_bounded() {
    let ring = LogRing::new();
    let held: Vec<_> = (0..LOG_WAITERS)
        .map(|_| {
            let (reply, answer) = oneshot::channel();
            ring.wait("x", 0, reply).unwrap();
            answer
        })
        .collect();
    let (reply, _answer) = oneshot::channel();
    assert_eq!(ring.wait("x", 0, reply), Err(TooManyWaiters));
    drop(held);
    let (reply, _answer) = oneshot::channel();
    assert_eq!(ring.wait("x", 0, reply), Ok(()));
}

#[test]
fn the_layer_keeps_the_message_and_the_fields() {
    let ring = LogRing::new();
    let subscriber = tracing_subscriber::registry().with(ring.layer());
    tracing::subscriber::with_default(subscriber, || {
        tracing::info!(character = 7, name = "alice", "character entered the world");
    });
    let (reply, mut answer) = oneshot::channel();
    ring.wait("entered", 0, reply).unwrap();
    let line = answer.try_recv().unwrap();
    assert_eq!(&*line.text, "character entered the world character=7 name=alice");
    assert_eq!(line.target, module_path!());
}
