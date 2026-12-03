//! [`Timestamp`] conversions: exact to the microsecond in both directions.

use persistence::Timestamp;
use std::time::{Duration, UNIX_EPOCH};

#[test]
fn system_times_truncate_to_microseconds() {
    let t = UNIX_EPOCH + Duration::new(1_764_720_000, 123_456_789);
    let stamp = Timestamp::from_system_time(t);
    assert_eq!(stamp.unix_micros(), 1_764_720_000_123_456);
    assert_eq!(
        stamp.to_system_time(),
        UNIX_EPOCH + Duration::new(1_764_720_000, 123_456_000)
    );
}

#[test]
fn times_before_the_epoch_round_towards_the_past() {
    // Truncating towards zero would move a pre-epoch time later; PostgreSQL rounds it down.
    let t = UNIX_EPOCH - Duration::new(1, 500);
    assert_eq!(Timestamp::from_system_time(t).unix_micros(), -1_000_001);
    let exact = UNIX_EPOCH - Duration::from_micros(7);
    assert_eq!(Timestamp::from_system_time(exact).unix_micros(), -7);
    assert_eq!(Timestamp::from_unix_micros(-7).to_system_time(), exact);
}

#[test]
fn adding_saturates() {
    let end = Timestamp::from_unix_micros(i64::MAX - 1).saturating_add(Duration::from_secs(1));
    assert_eq!(end.unix_micros(), i64::MAX);
    assert_eq!(
        Timestamp::from_unix_micros(5)
            .saturating_add(Duration::from_nanos(1999))
            .unix_micros(),
        6
    );
}

/// The range both backends store (council round 3: `i64::MIN` µs was stored by memory and refused by PostgreSQL).
#[test]
fn the_range_starts_at_the_earliest_timestamptz() {
    assert_eq!(Timestamp::from_unix_micros(i64::MIN), Timestamp::MIN);
    assert_eq!(
        Timestamp::from_unix_micros(Timestamp::MIN.unix_micros() - 1),
        Timestamp::MIN
    );
    let second = Timestamp::MIN.unix_micros() + 1;
    assert_eq!(Timestamp::from_unix_micros(second).unix_micros(), second);
    let past = UNIX_EPOCH - Duration::from_secs(300_000 * 365 * 86_400);
    assert_eq!(Timestamp::from_system_time(past), Timestamp::MIN);
    assert_eq!(Timestamp::from_unix_micros(i64::MAX), Timestamp::MAX);
}
