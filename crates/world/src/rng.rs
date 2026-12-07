//! [`Rng`]: the seeded generator of a shard. Game code draws every random number from it, so a run with the same seed
//! and the same messages gives the same result (`AGENTS.md` §1.6).

/// A seeded pseudo-random generator: xoshiro256** (Blackman and Vigna), its state filled from a 64-bit seed by
/// SplitMix64, as its authors recommend. Fast, small (32 bytes), and the same sequence on every platform; not for
/// secrets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rng {
    state: [u64; 4],
}

impl Rng {
    /// The generator of `seed`.
    #[must_use]
    pub fn seeded(seed: u64) -> Self {
        let mut mix = SplitMix64(seed);
        Self {
            state: [mix.next(), mix.next(), mix.next(), mix.next()],
        }
    }

    /// The generator of shard `index` in a world seeded with `world_seed`: every shard draws its own sequence, and the
    /// same shard of the same world always the same one.
    #[must_use]
    pub fn for_shard(world_seed: u64, index: u16) -> Self {
        // One SplitMix64 step over the pair separates the shards' seeds even for neighbouring world seeds.
        let mut mix = SplitMix64(world_seed ^ u64::from(index).rotate_left(32));
        Self::seeded(mix.next())
    }

    /// The generator that continues from `state` ([`Rng::state`]): a recording restores a shard's generator where it
    /// stood (`docs/spec/toolkit/recorder.md`). An all-zero state is the one state xoshiro never leaves; it is
    /// replaced by the state of seed 0.
    #[must_use]
    pub fn from_state(state: [u64; 4]) -> Self {
        if state == [0; 4] {
            return Self::seeded(0);
        }
        Self { state }
    }

    /// Where the generator stands: [`Rng::from_state`] continues the same sequence from here.
    #[must_use]
    pub const fn state(&self) -> [u64; 4] {
        self.state
    }

    /// The next 64 random bits.
    pub fn next_u64(&mut self) -> u64 {
        let [s0, s1, s2, s3] = &mut self.state;
        let result = s1.wrapping_mul(5).rotate_left(7).wrapping_mul(9);
        let t = *s1 << 17;
        *s2 ^= *s0;
        *s3 ^= *s1;
        *s1 ^= *s2;
        *s0 ^= *s3;
        *s2 ^= t;
        *s3 = s3.rotate_left(45);
        result
    }

    /// A number in `0..bound`, every one equally likely; `0` when `bound` is `0`.
    ///
    /// Lemire's multiply-and-reject method: one multiplication, and a rare second draw that keeps it unbiased.
    pub fn below(&mut self, bound: u64) -> u64 {
        if bound == 0 {
            return 0;
        }
        let mut product = u128::from(self.next_u64()) * u128::from(bound);
        // The low half decides whether the draw fell in the biased part (truncating is the point); the high half is
        // the result, below `bound`.
        if (product as u64) < bound {
            let threshold = bound.wrapping_neg() % bound;
            while (product as u64) < threshold {
                product = u128::from(self.next_u64()) * u128::from(bound);
            }
        }
        (product >> 64) as u64
    }

    /// A number in `low..=high`, every one equally likely; `low` when `high` is below it.
    pub fn between(&mut self, low: u64, high: u64) -> u64 {
        if high <= low {
            return low;
        }
        match (high - low).checked_add(1) {
            Some(span) => low + self.below(span),
            None => self.next_u64(), // The whole range of `u64`.
        }
    }

    /// The bytes it holds on the heap: none.
    #[must_use]
    pub const fn heap_bytes(&self) -> usize {
        0
    }
}

/// SplitMix64 (Steele, Lea and Flood), used only to spread a seed over the generator's state.
struct SplitMix64(u64);

impl SplitMix64 {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
}

/// The rules' draws (`rules::items`) come from the shard's generator.
impl rules::items::Draw for Rng {
    fn below(&mut self, bound: u64) -> u64 {
        Self::below(self, bound)
    }
}
