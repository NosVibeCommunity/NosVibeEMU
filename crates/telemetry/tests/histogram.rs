//! The histogram's buckets and percentiles.

use std::time::Duration;
use telemetry::{BUCKETS, Histogram};

#[test]
fn small_values_have_their_own_bucket() {
    for value in 0..8 {
        assert_eq!(Histogram::bucket_of(value), value as usize);
        assert_eq!(Histogram::bucket_bounds(value as usize), (value, value));
    }
}

#[test]
fn buckets_tile_the_range_without_gaps_and_stay_within_an_eighth() {
    let mut next = 0u64;
    for bucket in 0..BUCKETS {
        let (low, high) = Histogram::bucket_bounds(bucket);
        assert_eq!(low, next, "bucket {bucket} starts where the last one ended");
        assert!(high >= low);
        assert_eq!(Histogram::bucket_of(low), bucket);
        assert_eq!(Histogram::bucket_of(high), bucket);
        assert!(high - low <= low / 8, "bucket {bucket}: {low}..={high}");
        next = high.wrapping_add(1);
    }
    assert_eq!(next, 0, "the last bucket ends at u64::MAX");
}

#[test]
fn boundaries_of_a_power_of_two() {
    // 1024 ns = 2^10: buckets of 128 ns from there.
    assert_eq!(Histogram::bucket_of(1023), Histogram::bucket_of(1023 - 63));
    assert_ne!(Histogram::bucket_of(1023), Histogram::bucket_of(1024));
    assert_eq!(Histogram::bucket_bounds(Histogram::bucket_of(1024)), (1024, 1151));
    assert_eq!(Histogram::bucket_of(1151), Histogram::bucket_of(1024));
    assert_eq!(Histogram::bucket_of(1152), Histogram::bucket_of(1024) + 1);
}

#[test]
fn percentiles_answer_the_upper_bound_of_their_bucket() {
    let mut histogram = Histogram::new();
    for micros in 1..=100u64 {
        histogram.record(Duration::from_micros(micros));
    }
    let p = histogram.percentiles();
    assert_eq!((p.count, p.min, p.max), (100, 1_000, 100_000));
    assert_eq!(p.mean, 50_500);
    // The 50th value is 50 µs, in the bucket 49 152..=53 247 ns (4 096 wide between 2^15 and 2^16).
    assert_eq!(p.p50, 53_247);
    // The 99th is 99 µs, in 98 304..=102 399; capped by the maximum, 100 µs.
    assert_eq!(p.p99, 100_000);
    assert!(p.p90 >= 90_000 && p.p90 <= 90_000 + 90_000 / 8);
}

#[test]
fn an_empty_histogram_answers_zeros() {
    let histogram = Histogram::new();
    assert!(histogram.is_empty());
    assert_eq!(histogram.quantile(0.99), 0);
    assert_eq!(histogram.percentiles(), telemetry::Percentiles::default());
}

#[test]
fn one_value_is_every_percentile() {
    let mut histogram = Histogram::new();
    histogram.record_nanos(1_500_000);
    let p = histogram.percentiles();
    assert_eq!(
        (p.min, p.p50, p.p99, p.p999, p.max),
        (1_500_000, 1_500_000, 1_500_000, 1_500_000, 1_500_000)
    );
}

#[test]
fn merging_adds_the_values_of_both() {
    let (mut a, mut b) = (Histogram::new(), Histogram::new());
    a.record_nanos(10);
    b.record_nanos(1_000_000);
    b.record_nanos(5);
    a.merge(&b);
    let p = a.percentiles();
    assert_eq!((p.count, p.min, p.max), (3, 5, 1_000_000));
    a.clear();
    assert!(a.is_empty());
}

#[test]
fn recording_allocates_nothing() {
    let mut histogram = Histogram::new();
    let before = telemetry::thread_counters();
    for n in 0..10_000u64 {
        histogram.record_nanos(n * 977);
    }
    assert_eq!(telemetry::thread_counters().since(before).allocations, 0);
}
