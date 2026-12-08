//! The values `sp.level` and `sp.perfection` take (`docs/spec/specialists/cards.md` §3): a card level 1 to 99 with no
//! experience left, a perfection within the content's limits (100 perfections, no value past 50; D139).

use game_api::items::{Perfection, SpecialistProgress};
use system_specialists::commands::{perfection, with_level};

#[test]
fn a_level_sets_the_experience_to_zero() {
    let card = SpecialistProgress {
        level: 30,
        xp: 1234,
        ..SpecialistProgress::NEW
    };
    let set = with_level(card, 50).expect("in range");
    assert_eq!((set.level, set.xp), (50, 0));
    assert_eq!(with_level(card, 99).map(|c| c.level), Some(99));
    assert_eq!(with_level(card, 0), None);
    assert_eq!(with_level(card, 100), None);
}

#[test]
fn perfection_within_the_limits() {
    assert_eq!(
        perfection(100, [50; 8]),
        Some(Perfection {
            count: 100,
            values: [50; 8]
        })
    );
    assert_eq!(perfection(0, [0; 8]), Some(Perfection::NONE));
    assert_eq!(perfection(101, [0; 8]), None, "at most 100 perfections");
    let mut values = [10; 8];
    values[7] = 51;
    assert_eq!(perfection(5, values), None, "no value past 50");
}
