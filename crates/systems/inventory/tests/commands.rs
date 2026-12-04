//! The game masters' item commands' rules (`docs/spec/items/commands.md`): rune carving.

use crate::support::content;
use content::ChangeSet;
use game_api::Rng;
use system_inventory::commands::carve;

/// Y12: a rune at its last tier is never drawn again, so every step of a carving raises a tier while one can rise:
/// a weapon's two plain runes (three tiers each, the side's limit two) carved to 6 end at tiers 3 and 3, whatever the
/// draws; to 4, their tiers sum to 4.
#[test]
fn no_carving_step_is_lost_to_a_rune_at_its_last_tier() {
    let synthetic = content();
    let runes = synthetic.source().file("upgrades/runes.toml").expect("the runes file");
    let text = std::str::from_utf8(runes).unwrap();
    let steps: String = (1..=6).map(|level| format!("\n[[level]]\nlevel = {level}\n")).collect();
    let text = format!("{}{steps}", &text[..text.find("[[level]]").unwrap()]);
    let mut changes = ChangeSet::new();
    changes.write("upgrades/runes.toml", text.into_bytes());
    let prepared = content::prepare(&synthetic, changes).expect("six plain carving steps");
    let table = prepared.content().runes();
    for seed in 0..64 {
        let mut rng = Rng::seeded(seed);
        let lines = carve(table, false, false, 6, &mut rng);
        let tiers: Vec<(u16, u8)> = lines.iter().map(|line| (line.rune.get(), line.tier)).collect();
        assert_eq!(
            tiers.iter().map(|&(_, tier)| u32::from(tier)).sum::<u32>(),
            6,
            "seed {seed}: {tiers:?}"
        );
        let mut rng = Rng::seeded(seed);
        let lines = carve(table, false, false, 4, &mut rng);
        assert_eq!(
            lines.iter().map(|line| u32::from(line.tier)).sum::<u32>(),
            4,
            "seed {seed}"
        );
    }
}
