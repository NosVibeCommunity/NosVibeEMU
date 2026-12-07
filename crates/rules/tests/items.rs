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

/// Council P7B U14: a rune raised in place moves last, so the solvent undoes the rune the newest step carved, not
/// another of its kind. Synthetic runes: 1 and 2 plain weapon runes (rune 1 first in order).
#[test]
fn the_solvent_undoes_the_rune_the_last_step_raised() {
    use ids::RuneId;
    use rules::items::runes::{step, undo};
    let content = crate::stats::support::synthetic();
    let table = content.runes();
    let mut lines = vec![(RuneId::new(1), 1), (RuneId::new(2), 1)];
    let drawn = step(table, false, false, 2, &mut lines, &mut |_| 0);
    assert_eq!(drawn, Some((RuneId::new(1), 2)), "rune 1 raised");
    assert_eq!(lines, [(RuneId::new(2), 1), (RuneId::new(1), 2)], "and moved last");
    assert!(undo(table, 2, &mut lines));
    assert_eq!(
        lines,
        [(RuneId::new(2), 1), (RuneId::new(1), 1)],
        "the solvent took rune 1's tier"
    );
}
