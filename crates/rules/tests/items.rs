//! `rules::items`: the rarity a reputation-priced item rolls at a shop (owner question 4 of `docs/plan/phase-7.md`).

use rules::items::Draw;
use rules::items::rarity::reputation_rarity;

/// Answers each draw with the next scripted number.
struct Script(Vec<u64>);

impl Draw for Script {
    fn below(&mut self, bound: u64) -> u64 {
        let next = self.0.remove(0);
        assert!(next < bound, "{next} is not below {bound}");
        next
    }
}

#[test]
fn a_reputation_items_rarity_is_the_highest_whose_chance_is_above_the_draw() {
    // Reference server: rarities 1..7 from `{100, 100, 70, 50, 30, 15, 5, 1}` against a draw in 0..100.
    let cases = [
        (99, 1),
        (70, 1),
        (69, 2),
        (50, 2),
        (49, 3),
        (30, 3),
        (29, 4),
        (15, 4),
        (14, 5),
        (5, 5),
        (4, 6),
        (1, 6),
        (0, 7),
    ];
    for (draw, rarity) in cases {
        assert_eq!(reputation_rarity(&mut Script(vec![draw])), rarity, "draw {draw}");
    }
}
