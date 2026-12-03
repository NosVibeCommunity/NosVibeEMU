//! The token bucket per address.

use net::{RateLimit, RateLimiter};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::time::{Duration, Instant};

const SECOND: Duration = Duration::from_secs(1);

fn v4(last: u8) -> IpAddr {
    IpAddr::V4(Ipv4Addr::new(10, 0, 0, last))
}

#[test]
fn a_burst_then_one_per_refill() {
    let limiter = RateLimiter::new(RateLimit {
        burst: 3,
        refill: SECOND,
    });
    let t0 = Instant::now();
    assert!((0..3).all(|_| limiter.allow(v4(1), t0)));
    assert!(!limiter.allow(v4(1), t0));
    // Another address has its own bucket.
    assert!(limiter.allow(v4(2), t0));
    // Just before a whole period: nothing yet; at the period: one.
    assert!(!limiter.allow(v4(1), t0 + SECOND - Duration::from_nanos(1)));
    assert!(limiter.allow(v4(1), t0 + SECOND));
    assert!(!limiter.allow(v4(1), t0 + SECOND));
}

#[test]
fn the_part_of_a_period_not_completed_is_kept() {
    let limiter = RateLimiter::new(RateLimit {
        burst: 2,
        refill: SECOND,
    });
    let t0 = Instant::now();
    assert!(limiter.allow(v4(1), t0));
    assert!(limiter.allow(v4(1), t0));
    // 1.5 periods: one token, and the half period counts towards the next.
    let t1 = t0 + SECOND * 3 / 2;
    assert!(limiter.allow(v4(1), t1));
    assert!(!limiter.allow(v4(1), t1));
    assert!(limiter.allow(v4(1), t0 + SECOND * 2));
}

#[test]
fn a_long_pause_refills_up_to_the_burst_only() {
    let limiter = RateLimiter::new(RateLimit {
        burst: 2,
        refill: SECOND,
    });
    let t0 = Instant::now();
    assert!(limiter.allow(v4(1), t0));
    let later = t0 + SECOND * 100;
    assert!(limiter.allow(v4(1), later));
    assert!(limiter.allow(v4(1), later));
    assert!(!limiter.allow(v4(1), later));
}

#[test]
fn a_zero_burst_refuses_everything() {
    let limiter = RateLimiter::new(RateLimit {
        burst: 0,
        refill: SECOND,
    });
    assert!(!limiter.allow(v4(1), Instant::now()));
}

#[test]
fn ipv6_counts_per_64_and_mapped_ipv4_as_ipv4() {
    let limiter = RateLimiter::new(RateLimit {
        burst: 1,
        refill: SECOND,
    });
    let t0 = Instant::now();
    let a = IpAddr::V6(Ipv6Addr::new(0x2001, 0xdb8, 1, 2, 0, 0, 0, 1));
    let same_64 = IpAddr::V6(Ipv6Addr::new(0x2001, 0xdb8, 1, 2, 0xffff, 1, 2, 3));
    let other_64 = IpAddr::V6(Ipv6Addr::new(0x2001, 0xdb8, 1, 3, 0, 0, 0, 1));
    assert!(limiter.allow(a, t0));
    assert!(!limiter.allow(same_64, t0));
    assert!(limiter.allow(other_64, t0));

    let mapped = IpAddr::V6(Ipv4Addr::new(10, 0, 0, 9).to_ipv6_mapped());
    assert!(limiter.allow(v4(9), t0));
    assert!(!limiter.allow(mapped, t0));
}

#[test]
fn a_full_table_forgets_full_buckets_and_otherwise_refuses_new_addresses() {
    let limiter = RateLimiter::with_capacity(
        RateLimit {
            burst: 1,
            refill: SECOND,
        },
        2,
    );
    let t0 = Instant::now();
    assert!(limiter.allow(v4(1), t0));
    assert!(limiter.allow(v4(2), t0));
    // Both buckets are empty: a third address cannot take a place.
    assert!(!limiter.allow(v4(3), t0));
    // A period later both are full again, so they are forgotten and the new address gets a place.
    assert!(limiter.allow(v4(3), t0 + SECOND));
}

#[test]
fn a_full_table_sweeps_at_most_once_per_refill_after_a_failed_sweep() {
    // At the table's capacity with every bucket in use, each new address would sweep the whole table under the lock;
    // after a sweep that frees nothing, new addresses are refused at once until a refill period has passed.
    let limiter = RateLimiter::with_capacity(
        RateLimit {
            burst: 1,
            refill: SECOND,
        },
        1,
    );
    let t0 = Instant::now();
    let half = SECOND / 2;
    assert!(limiter.allow(v4(1), t0));
    // Address 1's bucket is full again at t0 + 1 s; the sweep at t0 + 0.6 s frees nothing.
    assert!(!limiter.allow(v4(2), t0 + half + half / 5));
    // At t0 + 1.1 s it could be forgotten, but the last failed sweep is less than a period ago: refused unswept.
    assert!(!limiter.allow(v4(2), t0 + SECOND + half / 5));
    // A period after the failed sweep, the next one runs and frees the place.
    assert!(limiter.allow(v4(2), t0 + SECOND + half + half / 5));
}
