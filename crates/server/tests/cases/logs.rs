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
