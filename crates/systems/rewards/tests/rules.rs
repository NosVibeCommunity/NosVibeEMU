//! The experience rules on the synthetic tables (`synthetic-content/progression.toml`: levels 100, 250, 500, ...;
//! the penalty free up to 3 levels above, then 80, 50, 20, beyond 5; experience ×2 up to level 2, job experience ×2
//! up to level 3; a non-owner's divided by 2; the refill up to level 4) (`docs/spec/rewards/experience.md`).

use crate::support::content;
use content::Specialists;
use game_api::{Earned, Levels};
use system_rewards::drops::penalised;
use system_rewards::experience::{Experience, Gains, add, kill_experience};

fn levels(level: u8, job: u8, hero: u8) -> Levels {
    Levels { level, job, hero }
}

/// Source: reference server, the experience generation (floors, the penalty by level difference, the low-level
/// multipliers, the division of a non-owner's).
#[test]
fn a_kill_gives_its_experience_with_the_penalty_and_the_low_level_multiplier() {
    let content = content();
    let p = content.progression();
    // Monster 1 of the synthetic content: level 3, 12 experience, 4 job experience.
    let low = kill_experience(p, &Specialists::default(), 1, 0, None, 3, 12, 4, false);
    assert_eq!(
        low,
        Experience {
            level: 24,
            job: 8,
            hero: 0,
            card: 0
        },
        "×2 at level 1"
    );
    assert_eq!(
        kill_experience(p, &Specialists::default(), 6, 0, None, 3, 12, 4, false),
        Experience {
            level: 12,
            job: 4,
            hero: 0,
            card: 0
        },
        "3 above: free"
    );
    // 4 above: 80 % of 12 is 9.6, floored.
    assert_eq!(
        kill_experience(p, &Specialists::default(), 7, 0, None, 3, 12, 4, false),
        Experience {
            level: 9,
            job: 3,
            hero: 0,
            card: 0
        }
    );
    assert_eq!(
        kill_experience(p, &Specialists::default(), 9, 0, None, 3, 12, 4, false),
        Experience {
            level: 2,
            job: 0,
            hero: 0,
            card: 0
        },
        "20 %"
    );
    // Past the steps: 5 %; a level above the table's highest counts as the highest (10: 7 above).
    assert_eq!(
        kill_experience(p, &Specialists::default(), 200, 0, None, 3, 100, 100, false).level,
        5
    );
    // A monster above the player: no penalty.
    assert_eq!(
        kill_experience(p, &Specialists::default(), 4, 0, None, 9, 12, 4, false),
        Experience {
            level: 12,
            job: 4,
            hero: 0,
            card: 0
        }
    );
    // A non-owner: divided by 2 after everything (24 → 12, 8 → 4); a hero gets hero experience.
    assert_eq!(
        kill_experience(p, &Specialists::default(), 1, 0, None, 3, 12, 4, true),
        Experience {
            level: 12,
            job: 4,
            hero: 0,
            card: 0
        }
    );
    assert_eq!(
        kill_experience(p, &Specialists::default(), 5, 1, None, 3, 12, 4, false).hero,
        12
    );
    // A monster worth nothing (or less) gives nothing.
    assert_eq!(
        kill_experience(p, &Specialists::default(), 1, 0, None, 3, -5, 0, false),
        Experience::default()
    );
}

/// Source: reference server, the final experience and the level up (the need taken off and the rest kept, 0 at the
/// highest level, an adventurer's job table, the refill every tenth of the bar up to level 20: here 4).
#[test]
fn experience_adds_up_to_levels() {
    let content = content();
    let p = content.progression();
    let mut l = levels(1, 1, 0);
    let mut e = Earned::default();
    let gains = add(
        p,
        true,
        &mut l,
        &mut e,
        Experience {
            level: 260,
            job: 0,
            hero: 0,
            card: 0,
        },
    );
    assert_eq!(
        (l, e.level_xp),
        (levels(2, 1, 0), 160),
        "100 for level 2, 160 left (250 needed)"
    );
    assert_eq!(
        gains,
        Gains {
            levels: 1,
            jobs: 0,
            heroes: 0,
            refilled: true
        }
    );

    // Several levels at once; at the highest (10) the experience is 0.
    let mut l = levels(8, 1, 0);
    let mut e = Earned::default();
    add(
        p,
        false,
        &mut l,
        &mut e,
        Experience {
            level: 1_000_000,
            job: 0,
            hero: 0,
            card: 0,
        },
    );
    assert_eq!((l.level, e.level_xp), (10, 0));
    let gains = add(
        p,
        false,
        &mut l,
        &mut e,
        Experience {
            level: 50,
            job: 0,
            hero: 0,
            card: 0,
        },
    );
    assert_eq!(
        (gains, e.level_xp),
        (Gains::default(), 0),
        "nothing at the highest level"
    );

    // An adventurer's job levels follow its table (40, 90, 160, 250) up to 5; another class's (60, 150, ...).
    let mut l = levels(5, 4, 0);
    let mut e = Earned::default();
    let gains = add(
        p,
        true,
        &mut l,
        &mut e,
        Experience {
            level: 0,
            job: 300,
            hero: 0,
            card: 0,
        },
    );
    assert_eq!((l.job, e.job_xp, gains.jobs), (5, 0, 1));
    let mut l = levels(5, 1, 0);
    let mut e = Earned::default();
    add(
        p,
        false,
        &mut l,
        &mut e,
        Experience {
            level: 0,
            job: 70,
            hero: 0,
            card: 0,
        },
    );
    assert_eq!((l.job, e.job_xp), (2, 10));

    // No hero experience before the first hero level.
    let mut l = levels(5, 1, 0);
    let mut e = Earned::default();
    assert_eq!(
        add(
            p,
            false,
            &mut l,
            &mut e,
            Experience {
                level: 0,
                job: 0,
                hero: 99_999,
                card: 0,
            }
        ),
        Gains::default()
    );
    assert_eq!(e.hero_xp, 0);
}

/// Source: reference server, the refill every tenth of the bar (`xp / (need / 10)` before and after).
#[test]
fn a_low_level_refills_each_tenth_of_its_bar() {
    let content = content();
    let p = content.progression();
    // Level 3 needs 500: a tenth is 50.
    let mut l = levels(3, 1, 0);
    let mut e = Earned {
        level_xp: 40,
        ..Earned::default()
    };
    assert!(
        !add(
            p,
            false,
            &mut l,
            &mut e,
            Experience {
                level: 5,
                job: 0,
                hero: 0,
                card: 0
            }
        )
        .refilled
    );
    assert!(
        add(
            p,
            false,
            &mut l,
            &mut e,
            Experience {
                level: 5,
                job: 0,
                hero: 0,
                card: 0
            }
        )
        .refilled,
        "45 → 50"
    );
    // Level 5 is above the refill's levels (4).
    let mut l = levels(5, 1, 0);
    let mut e = Earned::default();
    assert!(
        !add(
            p,
            false,
            &mut l,
            &mut e,
            Experience {
                level: 1000,
                job: 0,
                hero: 0,
                card: 0
            }
        )
        .refilled
    );
}

/// Source: reference server, the kill bonus's level penalty (more than the gap above a monster below the level);
/// the synthetic `[drops]`: a gap of 6 below level 8.
#[test]
fn the_drop_penalty_holds_far_above_a_low_monster() {
    let content = content();
    let p = content.progression();
    assert!(!penalised(p, 9, 3), "6 above: not more than the gap");
    assert!(penalised(p, 10, 3));
    assert!(!penalised(p, 20, 8), "a monster of the level itself is not penalised");
}

/// A monster's experience is its definition's offsets added to a base of its level (60 × level below 20, 70 × level
/// from it; job 120 up to level 60, 105 above), each at least 0.
///
/// Source: reference server, a monster's experience.
#[test]
fn a_monster_gives_its_level_base_plus_its_offsets() {
    use system_rewards::experience::monster_experience;
    assert_eq!(monster_experience(3, 12, 4), (192, 124));
    assert_eq!(monster_experience(19, 0, 0), (1140, 120));
    assert_eq!(monster_experience(20, 0, 0), (1400, 120));
    assert_eq!(monster_experience(61, 0, 0), (4270, 105));
    assert_eq!(monster_experience(43, -16_498, -200), (0, 0));
}

/// Transformed, the card gets the job experience with its own low-level multiplier (synthetic `specialists.toml`: ×10
/// up to card level 2, ×5 up to 4), and the character keeps half its job experience from card level 5, none below.
///
/// Source: reference server, the experience generation (the card's job experience with its low-level multiplier; the
/// character's job rate halved from card level 20 and 0 below) (`docs/spec/rewards/experience.md` §6).
#[test]
fn a_kill_while_transformed_feeds_the_card_and_shares_the_job_experience_by_its_level() {
    let content = content();
    let p = content.progression();
    let s = content.specialists();
    // Monster 1: level 3, 4 job experience; a character of level 6 takes it whole (×1, no penalty).
    let at = |card| kill_experience(p, s, 6, 0, card, 3, 12, 4, false);
    assert_eq!(
        (at(None).job, at(None).card),
        (4, 0),
        "untransformed: no card experience"
    );
    assert_eq!(
        (at(Some(1)).job, at(Some(1)).card),
        (0, 40),
        "card level 1: ×10, the character none"
    );
    assert_eq!((at(Some(2)).job, at(Some(2)).card), (0, 40), "level 2: the band's last");
    assert_eq!((at(Some(3)).job, at(Some(3)).card), (0, 20), "level 3: ×5");
    assert_eq!((at(Some(4)).job, at(Some(4)).card), (0, 20), "level 4: ×5");
    assert_eq!(
        (at(Some(5)).job, at(Some(5)).card),
        (2, 4),
        "level 5: ×1, the character half"
    );
    // A non-owner's is divided like the rest.
    assert_eq!(kill_experience(p, s, 6, 0, Some(1), 3, 12, 4, true).card, 20);
}

/// A grouped kill (D161, `experience.md` §6): the member's row share (`[groups]`: 69/120 level and 75/120 job for 2,
/// 52/120 and 60/120 for 3) × its level × the members / the sum of their levels, floored once; ÷ 3 when the owner is
/// outside the group. Alone (no split) it is the solo experience.
///
/// Source: reference server, the experience generation's group penalty.
#[test]
fn a_grouped_kill_splits_the_experience_by_level() {
    use system_rewards::experience::{ExperienceSplit, kill_experience_split};
    let content = content();
    let p = content.progression();
    let none = Specialists::default();
    let split = |members, member_level, sum_levels| {
        let row = p.group_share(members).unwrap();
        ExperienceSplit {
            level_share: row.level,
            job_share: row.job,
            denominator: p.groups().denominator,
            member_level,
            members,
            sum_levels,
        }
    };
    // Monster 1 (level 3, 12 experience, 4 job), members of level 5 (free of penalty, no low-level multiplier).
    let solo = kill_experience(p, &none, 5, 0, None, 3, 12, 4, false);
    assert_eq!(
        kill_experience_split(p, &none, 5, 0, None, 3, 12, 4, false, false, None),
        solo
    );
    // Two of level 5: 12 × 69/120 × 5 × 2 / 10 = 6.9 → 6; 4 × 75/120 = 2.5 → 2.
    let two = kill_experience_split(p, &none, 5, 0, None, 3, 12, 4, false, true, Some(split(2, 5, 10)));
    assert_eq!((two.level, two.job), (6, 2), "two of the same level");
    // Three of level 5: 12 × 52/120 = 5.2 → 5; 4 × 60/120 = 2.
    let three = kill_experience_split(p, &none, 5, 0, None, 3, 12, 4, false, true, Some(split(3, 5, 15)));
    assert_eq!((three.level, three.job), (5, 2), "three of the same level");
    // A member of level 5 with one of level 4 (sum 9): 12 × 69/120 × 5 × 2 / 9 = 7.66 → 7.
    let higher = kill_experience_split(p, &none, 5, 0, None, 3, 12, 4, false, true, Some(split(2, 5, 9)));
    assert_eq!(higher.level, 7, "the higher level takes more");
    // The owner outside the group: ÷ 3 (6 → 2, 2 → 0).
    let outside = kill_experience_split(p, &none, 5, 0, None, 3, 12, 4, true, true, Some(split(2, 5, 10)));
    assert_eq!(
        (outside.level, outside.job),
        (2, 0),
        "divided by the outside owner's divisor"
    );
    // Grouped without a share row still uses the group outside-owner divisor (3), not the solo divisor (2).
    let unscaled_solo = kill_experience_split(p, &none, 5, 0, None, 3, 12, 4, true, false, None);
    let unscaled_group = kill_experience_split(p, &none, 5, 0, None, 3, 12, 4, true, true, None);
    assert_eq!((unscaled_solo.level, unscaled_solo.job), (6, 2));
    assert_eq!(
        (unscaled_group.level, unscaled_group.job),
        (4, 1),
        "unscaled grouped kill still uses the group outside-owner divisor"
    );
}
