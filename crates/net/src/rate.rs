//! Rate limits per IP address: a token bucket per address.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

/// How often something may happen per IP address: up to `burst` at once, then one more every `refill`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RateLimit {
    /// How many may happen in a row, from a full bucket. `0` refuses everything.
    pub burst: u32,
    /// The time after which one more may happen.
    pub refill: Duration,
}

/// The most addresses a limiter tracks. When it is full and no tracked address has a full bucket again (so none can
/// be forgotten), a new address is refused: a flood of addresses must not grow memory without bound. A sweep that
/// frees nothing is not repeated for a refill period: until then new addresses are refused at once, without walking
/// the table under its lock.
pub const MAX_TRACKED: usize = 65_536;

/// A [`RateLimit`] per IP address.
///
/// IPv6 addresses count per `/64` (one subscriber's network usually), IPv4-mapped IPv6 addresses as their IPv4
/// address. Time is an argument, so tests choose it.
#[derive(Debug)]
pub struct RateLimiter {
    limit: RateLimit,
    capacity: usize,
    table: Mutex<Table>,
}

#[derive(Debug, Default)]
struct Table {
    buckets: HashMap<IpAddr, Bucket>,
    /// When the last sweep of a full table freed nothing.
    failed_sweep: Option<Instant>,
}

#[derive(Debug, Clone, Copy)]
struct Bucket {
    tokens: u32,
    /// When the bucket last gained a token (or was created).
    refilled: Instant,
}

impl RateLimiter {
    /// A limiter of `limit`, tracking at most [`MAX_TRACKED`] addresses.
    #[must_use]
    pub fn new(limit: RateLimit) -> Self {
        Self::with_capacity(limit, MAX_TRACKED)
    }

    /// A limiter of `limit`, tracking at most `capacity` addresses.
    #[must_use]
    pub fn with_capacity(limit: RateLimit, capacity: usize) -> Self {
        Self {
            limit,
            capacity,
            table: Mutex::new(Table::default()),
        }
    }

    /// Whether `ip` may do one more at `now`; if so, it is counted.
    pub fn allow(&self, ip: IpAddr, now: Instant) -> bool {
        if self.limit.burst == 0 {
            return false;
        }
        let key = bucket_key(ip);
        // No code panics while holding the lock, and the map stays valid at every step.
        let mut table = self.table.lock().unwrap_or_else(PoisonError::into_inner);
        let Table { buckets, failed_sweep } = &mut *table;
        if !buckets.contains_key(&key) && buckets.len() >= self.capacity {
            let limit = self.limit;
            if failed_sweep.is_some_and(|at| now.saturating_duration_since(at) < limit.refill) {
                return false;
            }
            buckets.retain(|_, bucket| refilled(*bucket, limit, now).tokens < limit.burst);
            if buckets.len() >= self.capacity {
                *failed_sweep = Some(now);
                return false;
            }
            *failed_sweep = None;
        }
        let bucket = buckets.entry(key).or_insert(Bucket {
            tokens: self.limit.burst,
            refilled: now,
        });
        *bucket = refilled(*bucket, self.limit, now);
        if bucket.tokens == 0 {
            return false;
        }
        bucket.tokens -= 1;
        true
    }
}

/// The bucket at `now`: one token more per whole `refill` since it was last refilled, up to the burst. The part of a
/// period not yet completed is kept.
fn refilled(bucket: Bucket, limit: RateLimit, now: Instant) -> Bucket {
    if bucket.tokens >= limit.burst {
        return Bucket {
            tokens: limit.burst,
            refilled: now,
        };
    }
    let elapsed = now.saturating_duration_since(bucket.refilled);
    let period = limit.refill.as_nanos().max(1);
    let periods = elapsed.as_nanos() / period;
    let missing = u128::from(limit.burst - bucket.tokens);
    if periods >= missing {
        return Bucket {
            tokens: limit.burst,
            refilled: now,
        };
    }
    // `periods < missing <= u32::MAX`, so both conversions are exact.
    let gained = u32::try_from(periods).unwrap_or(u32::MAX);
    let spent = Duration::from_nanos(u64::try_from(periods * period).unwrap_or(u64::MAX));
    Bucket {
        tokens: bucket.tokens + gained,
        refilled: bucket.refilled + spent,
    }
}

/// The address a bucket is kept for: IPv4 as is, IPv6 cut to its `/64`.
pub(crate) fn bucket_key(ip: IpAddr) -> IpAddr {
    match ip.to_canonical() {
        IpAddr::V4(v4) => IpAddr::V4(v4),
        IpAddr::V6(v6) => {
            let bits = u128::from(v6) & !((1_u128 << 64) - 1);
            IpAddr::V6(bits.into())
        }
    }
}
