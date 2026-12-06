//! The experience rules on the synthetic tables (`synthetic-content/progression.toml`: levels 100, 250, 500, ...;
//! the penalty free up to 3 levels above, then 80, 50, 20, beyond 5; experience ×2 up to level 2, job experience ×2
//! up to level 3; a non-owner's divided by 2; the refill up to level 4) (`docs/spec/rewards/experience.md`).

use crate::support::content;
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
    let low = kill_experience(p, 1, 0, 3, 12, 4, false);
    assert_eq!(
        low,
        Experience {
            level: 24,
            job: 8,
            hero: 0
        },
        "×2 at level 1"
    );
    assert_eq!(
        kill_experience(p, 6, 0, 3, 12, 4, false),
        Experience {
            level: 12,
            job: 4,
            hero: 0
        },
        "3 above: free"
    );
    // 4 above: 80 % of 12 is 9.6, floored.
    assert_eq!(
        kill_experience(p, 7, 0, 3, 12, 4, false),
        Experience {
            level: 9,
            job: 3,
            hero: 0
        }
    );
    assert_eq!(
        kill_experience(p, 9, 0, 3, 12, 4, false),
        Experience {
            level: 2,
            job: 0,
            hero: 0
        },
        "20 %"
    );
    // Past the steps: 5 %; a level above the table's highest counts as the highest (10: 7 above).
    assert_eq!(kill_experience(p, 200, 0, 3, 100, 100, false).level, 5);
    // A monster above the player: no penalty.
    assert_eq!(
        kill_experience(p, 4, 0, 9, 12, 4, false),
        Experience {
            level: 12,
            job: 4,
            hero: 0
        }
    );
    // A non-owner: divided by 2 after everything (24 → 12, 8 → 4); a hero gets hero experience.
    assert_eq!(
        kill_experience(p, 1, 0, 3, 12, 4, true),
        Experience {
            level: 12,
            job: 4,
            hero: 0
        }
    );
    assert_eq!(kill_experience(p, 5, 1, 3, 12, 4, false).hero, 12);
    // A monster worth nothing (or less) gives nothing.
    assert_eq!(kill_experience(p, 1, 0, 3, -5, 0, false), Experience::default());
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
                hero: 99_999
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
                hero: 0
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
                hero: 0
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
                hero: 0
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

/// The full content's monsters (when the machine has it, `NOSVIBE_FULL_CONTENT`): NosVille's monster 333 (level 1,
/// no offsets) gives 60 and 120, not 0; monster 154 (level 55, -3000, -99) gives 850 and 21; monster 177 (level 70,
/// 7000, 200) 11900 and 305; monster 543 (level 43, -16498) none.
#[test]
fn the_full_contents_monsters_give_their_experience() {
    use system_rewards::experience::monster_experience;
    let Some(dir) = std::env::var_os("NOSVIBE_FULL_CONTENT").filter(|dir| !dir.is_empty()) else {
        println!("NOSVIBE_FULL_CONTENT is not set: the full-content check did not run");
        return;
    };
    let full = content::load(std::path::Path::new(&dir)).unwrap_or_else(|e| panic!("the full content: {e}"));
    let of = |vnum: u32| {
        let def = full.monster(ids::MonsterVnum::new(vnum)).expect("the monster");
        monster_experience(def.level, def.xp, def.job_xp)
    };
    assert_eq!(of(333), (60, 120));
    assert_eq!(of(154), (850, 21));
    assert_eq!(of(177), (11_900, 305));
    assert_eq!(of(543), (0, 120));
}
