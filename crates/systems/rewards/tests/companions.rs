//! A kill's part for the companions on the synthetic `companions.toml` (level table 100, 250, 500, ...; pets × 0.05,
//! partners × 0.2; owner multipliers pet 1.04, partner 1.06, both 1.08; shares partner 0.2 (0.25 with a pet), pet
//! 0.05 (0.0625 with a partner); companion level 10 at most) (`docs/spec/companions/combat.md` §3).

use crate::support::content;
use system_rewards::companions::{Gained, gain, share};

/// Source: reference server, the mate's experience event (one level per gain, never past the owner's level, nothing
/// above it, a full bar kept at its level).
#[test]
fn a_companion_gains_one_level_at_a_time_and_never_passes_its_owner() {
    let content = content();
    let rules = content.companions();
    // A pet of level 3 needs 500 × 0.05 = 25; a partner 500 × 0.2 = 100.
    assert_eq!(
        gain(rules, false, 5, 3, 20, 9),
        Gained {
            level: 4,
            xp: 4,
            levelled: true
        }
    );
    assert_eq!(
        gain(rules, true, 5, 3, 20, 9),
        Gained {
            level: 3,
            xp: 29,
            levelled: false
        }
    );
    // Much more than a level: one level, the rest carried.
    assert_eq!(gain(rules, false, 9, 3, 0, 1000).level, 4);
    // At its owner's level: the bar fills and stays full.
    assert_eq!(
        gain(rules, false, 3, 3, 20, 9),
        Gained {
            level: 3,
            xp: 25,
            levelled: false
        }
    );
    assert_eq!(gain(rules, false, 3, 3, 25, 9).xp, 25);
    // Above its owner's level: nothing.
    assert_eq!(gain(rules, false, 2, 3, 20, 9).xp, 20);
    // At the highest level (10): 0 experience.
    assert_eq!(
        gain(rules, false, 10, 10, 7, 9),
        Gained {
            level: 10,
            xp: 0,
            levelled: false
        }
    );
    // Reaching the highest level leaves no experience.
    assert_eq!(
        gain(rules, false, 10, 9, 370, 9),
        Gained {
            level: 10,
            xp: 0,
            levelled: true
        }
    );
}

/// Source: reference server, the experience generation's mate part (`⌊⌊xp × share × rate⌋ × penalty⌋`, the share by
/// whether the other kind's member lives).
#[test]
fn each_team_member_takes_its_share_by_the_others_state() {
    let content = content();
    let rules = content.companions();
    assert_eq!(share(rules, false, false, 180, 1, 100), 9);
    assert_eq!(share(rules, false, true, 180, 1, 100), 11);
    assert_eq!(share(rules, true, false, 180, 1, 100), 36);
    assert_eq!(share(rules, true, true, 180, 1, 100), 45);
    // The owner's penalty, floored after the share: 36 × 50 % = 18; × 5 % = 1.
    assert_eq!(share(rules, true, false, 180, 1, 50), 18);
    assert_eq!(share(rules, true, false, 180, 1, 5), 1);
    assert_eq!(share(rules, true, false, 180, 2, 100), 72);
}
