//! The game masters' item commands' rules (`docs/spec/items/commands.md`): rune carving, the cellon bound and the
//! events of `item.create`.

use crate::support::{CH1, content, entered, hero};
use content::ChangeSet;
use game_api::Rng;
use game_api::items::ItemEventKind;
use ids::{CellonOptionId, CharacterId};
use system_inventory::commands::{carve, cellon_most};
use testkit::sim::CommandCaller;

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

/// Y6: a cellon line is bounded by the jewel's cellon level: the top of the option's range at the highest level it
/// has up to the jewel's; an option that starts above the jewel's level is not available.
#[test]
fn a_cellon_line_is_bounded_by_the_jewels_cellon_level() {
    let content = content();
    let option = |id: u8| {
        content
            .cellons()
            .option(CellonOptionId::new(id))
            .expect("a synthetic option")
    };
    // HP: [12, 40], [44, 70], [75, 99] at levels 1 to 3.
    assert_eq!(
        [1, 2, 3, 5].map(|level| cellon_most(option(0), level)),
        [Some(40), Some(70), Some(99), Some(99)]
    );
    // Option 4 from level 2: [2, 6], [7, 11].
    assert_eq!(
        [1, 2, 3, 4].map(|level| cellon_most(option(4), level)),
        [None, Some(6), Some(11), Some(11)]
    );
}

/// Y14: an item made onto a stack is no new item: the stack's event is `changed`, by the amount added; a new stack is
/// `created` with its amount.
#[test]
fn an_item_made_onto_a_stack_logs_a_change_of_the_stack() {
    let (mut sim, _) = entered(hero(1, Vec::new()));
    for amount in [10, 5] {
        let answer = sim
            .command(
                CH1,
                "item.create",
                &format!("vnum=1002 amount={amount} player=Hero1"),
                CommandCaller::Operator,
            )
            .unwrap();
        assert!(answer.is_ok(), "{answer:?}");
    }
    let shard = sim.shard(0).unwrap();
    let world = shard.world();
    let player = world.player_by_character(CharacterId::new(1)).unwrap();
    let events: Vec<_> = world
        .player(player)
        .unwrap()
        .items()
        .events()
        .iter()
        .map(|pending| {
            let event = &pending.event;
            (event.kind, event.item, event.amount, event.detail.clone())
        })
        .collect();
    assert_eq!(events.len(), 2, "{events:?}");
    assert_eq!((events[0].0, events[0].2), (ItemEventKind::Created, 10));
    assert_eq!(
        events[1],
        (
            ItemEventKind::Changed,
            events[0].1,
            5,
            Some(r#"{"added":5,"amount":15}"#.into())
        )
    );
}
