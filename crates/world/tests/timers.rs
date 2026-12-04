//! Timers: deadline order, ties in scheduling order, cancelling.

use world::{GameTime, Timers};

const fn at(ms: u64) -> GameTime {
    GameTime::from_millis(ms)
}

fn due(timers: &mut Timers<&'static str>, now: u64) -> Vec<&'static str> {
    let mut fired = Vec::new();
    while let Some((_, name)) = timers.pop_due(at(now)) {
        fired.push(name);
    }
    fired
}

#[test]
fn timers_fire_by_deadline_and_ties_in_scheduling_order() {
    let mut timers = Timers::new();
    timers.schedule(at(30), "c");
    timers.schedule(at(10), "a1");
    timers.schedule(at(20), "b");
    timers.schedule(at(10), "a2");
    timers.schedule(at(10), "a3");
    assert_eq!(timers.next_deadline(), Some(at(10)));
    assert_eq!(due(&mut timers, 9), Vec::<&str>::new());
    assert_eq!(due(&mut timers, 20), ["a1", "a2", "a3", "b"]);
    assert_eq!(timers.next_deadline(), Some(at(30)));
    assert_eq!(due(&mut timers, 1000), ["c"]);
    assert_eq!(timers.next_deadline(), None);
    assert!(timers.is_empty());
}

#[test]
fn a_timer_in_the_past_fires_at_the_next_run_with_its_deadline() {
    let mut timers = Timers::new();
    timers.schedule(at(5), "late");
    assert_eq!(timers.pop_due(at(100)), Some((at(5), "late")));
}

#[test]
fn a_cancelled_timer_never_fires_and_its_key_misses_once_the_slot_is_reused() {
    let mut timers = Timers::new();
    let first = timers.schedule(at(10), "first");
    timers.schedule(at(20), "second");
    assert_eq!(timers.cancel(first), Some("first"));
    assert_eq!(timers.cancel(first), None);
    // The freed slot is reused by the next timer; the old key must not cancel it.
    timers.schedule(at(15), "third");
    assert_eq!(timers.cancel(first), None);
    assert_eq!(timers.next_deadline(), Some(at(15)));
    assert_eq!(due(&mut timers, 100), ["third", "second"]);
}

#[test]
fn many_cancelled_timers_leave_the_live_ones_in_order() {
    let mut timers = Timers::new();
    let keys: Vec<_> = (0..1000u64).map(|n| timers.schedule(at(1000 - n), "gone")).collect();
    timers.schedule(at(500), "kept");
    for key in keys {
        timers.cancel(key);
    }
    assert_eq!(timers.len(), 1);
    assert_eq!(timers.next_deadline(), Some(at(500)));
    assert_eq!(due(&mut timers, 2000), ["kept"]);
}

/// The recorder's snapshot lists the timers in the order they fire; cancelled ones are not there.
#[test]
fn pending_timers_are_listed_in_firing_order() {
    let mut timers = Timers::new();
    timers.schedule(at(30), "c");
    let gone = timers.schedule(at(5), "cancelled");
    timers.schedule(at(10), "a1");
    timers.schedule(at(10), "a2");
    timers.cancel(gone);
    let pending: Vec<(u64, &str)> = timers
        .pending()
        .into_iter()
        .map(|(deadline, _, name)| (deadline.as_millis(), *name))
        .collect();
    assert_eq!(pending, [(10, "a1"), (10, "a2"), (30, "c")]);
}
