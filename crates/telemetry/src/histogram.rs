//! [`Histogram`]: durations in fixed log-linear buckets.
//!
//! Values are nanoseconds. Below 8 every value has its own bucket; above, each power of two is cut into 8 equal
//! buckets, so a bucket is at most 12.5 % wide relative to its lower bound, from 8 ns up to the whole range of `u64`.
//! Recording is an index computation and an increment: no allocation, no branch on the value's size beyond one
//! comparison. A percentile answers the upper bound of its bucket (never below the true value); the minimum, maximum
//! and sum are kept exactly.

use std::time::Duration;

/// Sub-buckets per power of two (a power of two itself).
const SUB: u64 = 8;
/// `log2(SUB)`.
const SUB_BITS: u32 = 3;
/// How many buckets: 8 exact ones, then 8 per power of two from 2^3 to 2^63.
pub const BUCKETS: usize = (SUB as usize) * (64 - SUB_BITS as usize + 1);

/// Durations in fixed buckets (see the module documentation). About 4 KiB; owned by the thread that records.
#[derive(Clone, PartialEq, Eq)]
pub struct Histogram {
    counts: [u64; BUCKETS],
    count: u64,
    sum: u128,
    min: u64,
    max: u64,
}

impl core::fmt::Debug for Histogram {
    /// Its percentiles, not its buckets.
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_tuple("Histogram").field(&self.percentiles()).finish()
    }
}

impl Default for Histogram {
    fn default() -> Self {
        Self::new()
    }
}

/// The usual percentiles of a [`Histogram`], in nanoseconds (each the upper bound of its bucket, capped by the
/// maximum).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Percentiles {
    /// How many values.
    pub count: u64,
    /// The smallest value.
    pub min: u64,
    /// The median.
    pub p50: u64,
    /// The 90th percentile.
    pub p90: u64,
    /// The 99th percentile.
    pub p99: u64,
    /// The 99.9th percentile.
    pub p999: u64,
    /// The largest value.
    pub max: u64,
    /// The mean, rounded down.
    pub mean: u64,
}

impl Histogram {
    /// An empty histogram.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            counts: [0; BUCKETS],
            count: 0,
            sum: 0,
            min: u64::MAX,
            max: 0,
        }
    }

    /// The bucket of a value.
    #[must_use]
    pub const fn bucket_of(nanos: u64) -> usize {
        if nanos < SUB {
            return nanos as usize;
        }
        let top = 63 - nanos.leading_zeros(); // At least SUB_BITS.
        let shift = top - SUB_BITS;
        let sub = (nanos >> shift) & (SUB - 1);
        ((top - SUB_BITS + 1) as usize) * (SUB as usize) + sub as usize
    }

    /// The smallest and largest value of a bucket.
    #[must_use]
    pub const fn bucket_bounds(bucket: usize) -> (u64, u64) {
        let sub_count = SUB as usize;
        if bucket < sub_count {
            return (bucket as u64, bucket as u64);
        }
        let shift = (bucket / sub_count - 1) as u32;
        let sub = (bucket % sub_count) as u64;
        let low = (SUB + sub) << shift;
        let width = 1u64 << shift;
        (low, low + (width - 1))
    }

    /// Records one value, in nanoseconds.
    pub fn record_nanos(&mut self, nanos: u64) {
        if let Some(slot) = self.counts.get_mut(Self::bucket_of(nanos)) {
            *slot += 1;
        }
        self.count += 1;
        self.sum += u128::from(nanos);
        self.min = self.min.min(nanos);
        self.max = self.max.max(nanos);
    }

    /// Records one duration (saturating at `u64::MAX` nanoseconds, about 584 years).
    pub fn record(&mut self, duration: Duration) {
        self.record_nanos(u64::try_from(duration.as_nanos()).unwrap_or(u64::MAX));
    }

    /// How many values were recorded.
    #[must_use]
    pub const fn count(&self) -> u64 {
        self.count
    }

    /// Whether nothing was recorded.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// The value at or below which a fraction `quantile` (0 to 1) of the values lie: the upper bound of the bucket that
    /// holds that rank, capped by the maximum; 0 when empty.
    #[must_use]
    pub fn quantile(&self, quantile: f64) -> u64 {
        if self.count == 0 {
            return 0;
        }
        // The rank of the value, from 1: at least the first, at most the last.
        let wanted = (quantile.clamp(0.0, 1.0) * self.count as f64).ceil() as u64;
        let rank = wanted.clamp(1, self.count);
        let mut seen = 0;
        for (bucket, &count) in self.counts.iter().enumerate() {
            seen += count;
            if seen >= rank {
                return Self::bucket_bounds(bucket).1.min(self.max);
            }
        }
        self.max
    }

    /// The usual percentiles.
    #[must_use]
    pub fn percentiles(&self) -> Percentiles {
        if self.count == 0 {
            return Percentiles::default();
        }
        Percentiles {
            count: self.count,
            min: self.min,
            p50: self.quantile(0.5),
            p90: self.quantile(0.9),
            p99: self.quantile(0.99),
            p999: self.quantile(0.999),
            max: self.max,
            mean: u64::try_from(self.sum / u128::from(self.count)).unwrap_or(u64::MAX),
        }
    }

    /// Adds the values of `other` (histograms of several threads or runs).
    pub fn merge(&mut self, other: &Self) {
        for (mine, theirs) in self.counts.iter_mut().zip(other.counts.iter()) {
            *mine += theirs;
        }
        self.count += other.count;
        self.sum += other.sum;
        self.min = self.min.min(other.min);
        self.max = self.max.max(other.max);
    }

    /// Forgets every value.
    pub fn clear(&mut self) {
        *self = Self::new();
    }
}
