//! The seeded generator: its sequence against an independent implementation, and the fairness of its ranges.

use world::Rng;

/// xoshiro256** seeded by SplitMix64, computed by a separate Python implementation of the two published algorithms
/// (Blackman and Vigna's reference code): the generator is the published one, so a seed means the same everywhere.
#[test]
fn the_sequence_is_xoshiro256_starstar_seeded_by_splitmix64() {
    let mut rng = Rng::seeded(0);
    let drawn: Vec<u64> = (0..4).map(|_| rng.next_u64()).collect();
    assert_eq!(
        drawn,
        [
            0x99ec_5f36_cb75_f2b4,
            0xbf6e_1f78_4956_452a,
            0x1a5f_849d_4933_e6e0,
            0x6aa5_94f1_262d_2d2c
        ]
    );
    let mut rng = Rng::seeded(0x5EED);
    assert_eq!(rng.next_u64(), 0xef33_f170_5524_4b74);
}

#[test]
fn draws_below_a_bound_match_the_reference() {
    // Lemire's method over the same sequence, from the same Python implementation.
    let mut rng = Rng::seeded(42);
    let drawn: Vec<u64> = (0..12).map(|_| rng.below(10)).collect();
    assert_eq!(drawn, [0, 3, 6, 9, 9, 7, 7, 8, 7, 5, 6, 2]);
}

#[test]
fn every_shard_of_a_world_has_its_own_sequence() {
    let mut first = Rng::for_shard(7, 1);
    assert_eq!(first.next_u64(), 0xdd79_f0d9_4ab2_a507);
    let mut again = Rng::for_shard(7, 1);
    let mut other = Rng::for_shard(7, 0);
    let mut next_world = Rng::for_shard(8, 1);
    again.next_u64();
    let next = again.next_u64();
    assert_eq!(next, 0x7444_d462_cd9d_f704);
    assert_ne!(other.next_u64(), 0xdd79_f0d9_4ab2_a507);
    assert_ne!(next_world.next_u64(), 0xdd79_f0d9_4ab2_a507);
}

#[test]
fn ranges_hold_their_bounds() {
    let mut rng = Rng::seeded(1);
    assert_eq!(rng.below(0), 0);
    assert_eq!(rng.below(1), 0);
    assert_eq!(rng.between(5, 5), 5);
    assert_eq!(rng.between(9, 3), 9, "an empty range gives its low end");
    for _ in 0..1000 {
        assert!(rng.below(3) < 3);
        let n = rng.between(10, 12);
        assert!((10..=12).contains(&n));
    }
    // The whole range of `u64` does not overflow.
    rng.between(0, u64::MAX);
}

#[test]
fn small_ranges_are_fair() {
    // 60,000 draws over 6 values: each count within 3% of 10,000 (a biased draw, such as a plain modulo of a
    // narrow range, would still pass here; the vectors above pin the method, this pins the use of the high half).
    let mut rng = Rng::seeded(2024);
    let mut counts = [0u32; 6];
    for _ in 0..60_000 {
        counts[usize::try_from(rng.below(6)).unwrap()] += 1;
    }
    for count in counts {
        assert!((9_700..=10_300).contains(&count), "{counts:?}");
    }
}

/// A recording restores the generator where it stood: the same numbers follow.
#[test]
fn a_generator_continues_from_its_state() {
    let mut rng = Rng::seeded(42);
    for _ in 0..5 {
        rng.next_u64();
    }
    let mut restored = Rng::from_state(rng.state());
    for _ in 0..100 {
        assert_eq!(restored.next_u64(), rng.next_u64());
    }
    // The all-zero state would give zeros for ever: it is refused.
    assert_ne!(Rng::from_state([0; 4]).next_u64(), 0);
}
