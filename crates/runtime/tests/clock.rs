//! The clock and the save worker's backoff (`docs/spec/world/saves.md` §3, §5).

use runtime::{Clock, ClockMode, SavePolicy, default_shards};
use std::time::Duration;
use world::GameTime;

#[test]
fn a_manual_clock_moves_only_when_told() {
    let clock = Clock::new(ClockMode::Manual);
    assert_eq!(clock.now(), GameTime::ZERO);
    std::thread::sleep(Duration::from_millis(5));
    assert_eq!(clock.now(), GameTime::ZERO);
    assert_eq!(clock.advance(1500), Some(GameTime::from_millis(1500)));
    assert_eq!(clock.advance(500), Some(GameTime::from_millis(2000)));
    assert_eq!(clock.now(), GameTime::from_millis(2000));
}

#[test]
fn a_real_clock_is_not_moved_by_hand() {
    let clock = Clock::new(ClockMode::Real);
    assert_eq!(clock.advance(60_000), None);
    assert!(clock.now() < GameTime::from_millis(60_000));
}

#[test]
fn how_long_a_shard_sleeps() {
    let now = GameTime::from_millis(1000);
    for mode in [ClockMode::Real, ClockMode::Manual] {
        // No deadline: until a message comes.
        assert_eq!(Clock::wait_until(mode, now, None), None);
        // Due or overdue: not at all.
        assert_eq!(Clock::wait_until(mode, now, Some(now)), Some(Duration::ZERO));
        assert_eq!(
            Clock::wait_until(mode, now, Some(GameTime::from_millis(10))),
            Some(Duration::ZERO)
        );
    }
    // A later deadline: the real clock sleeps until it; the manual clock never reaches it on its own.
    let later = Some(GameTime::from_millis(1250));
    assert_eq!(
        Clock::wait_until(ClockMode::Real, now, later),
        Some(Duration::from_millis(250))
    );
    assert_eq!(Clock::wait_until(ClockMode::Manual, now, later), None);
}

#[test]
fn backoff_doubles_up_to_its_cap() {
    let policy = SavePolicy::default();
    let waits: Vec<u64> = (1..=8)
        .map(|n| u64::try_from(policy.backoff(n).as_millis()).unwrap())
        .collect();
    assert_eq!(waits, [100, 200, 400, 800, 1600, 2000, 2000, 2000]);
    // Far beyond the cap, no overflow.
    assert_eq!(policy.backoff(u32::MAX), Duration::from_secs(2));
    // The waits before the last of the eight attempts stay well inside the lobby's 30 s bound on leaving.
    let total: Duration = (1..policy.attempts).map(|n| policy.backoff(n)).sum();
    assert_eq!(total, Duration::from_millis(7100));
}

#[test]
fn one_shard_per_channel_up_to_two() {
    assert_eq!(
        [0, 1, 2, 3, 8].map(default_shards),
        [1, 1, 2, 2, 2],
        "D18: min(channels, 2), at least 1"
    );
}

/// `time.freeze` (`docs/spec/toolkit/commands.md`): a running clock frozen stands at the time it showed, moves only by
/// hand, and resumed runs on from there; its time never goes back.
#[test]
fn a_running_clock_frozen_and_resumed_never_goes_back() {
    let clock = Clock::new(ClockMode::Real);
    std::thread::sleep(Duration::from_millis(3));
    let frozen = clock.freeze();
    assert!(frozen >= GameTime::from_millis(3));
    assert_eq!(clock.mode(), ClockMode::Manual);
    std::thread::sleep(Duration::from_millis(3));
    assert_eq!(clock.now(), frozen);
    // Freezing again changes nothing.
    assert_eq!(clock.freeze(), frozen);
    let moved = clock.advance(60_000).unwrap();
    assert_eq!(moved.millis_since(frozen), 60_000);
    assert_eq!(clock.resume(), moved);
    assert_eq!(clock.mode(), ClockMode::Real);
    assert!(clock.now() >= moved);
    // A resumed clock is not moved by hand.
    assert_eq!(clock.advance(1), None);
    // Frozen again right away: it stands where it ran to, not back at the machine's clock.
    assert!(clock.freeze() >= moved);
}
