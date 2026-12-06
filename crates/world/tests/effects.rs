//! Running buffs on an entity (`world::Effects`, `docs/spec/combat/buffs.md` §1): what lands, when its side effects
//! start, when its periodic effects tick, and a recording's restore.

use content::{Content, ContentVersion};
use ids::CardId;
use world::{Buff, Effects, GameTime, MS_PER_INTERVAL};

/// The synthetic content (its cards).
fn content() -> Content {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../synthetic-content");
    content::load(&root).expect("the synthetic content loads")
}

fn at(ms: u64) -> GameTime {
    GameTime::ZERO.plus_millis(ms)
}

/// Card 2 of the synthetic content: 10 s, its side effect after 2 s (`side_effects_delay = 20`: tenths), card 1 may
/// follow it. Card 3: a bleeding every interval of 1 for 10 s.
///
/// Source: reference server, a buff's duration and second BCards' delay in tenths of a second; a periodic BCard every
/// `interval × 2` seconds from the first tick after it landed.
#[test]
fn a_buffs_deadlines_are_its_end_its_side_effects_and_its_ticks() {
    let content = content();
    let (two, three) = (
        content.card(CardId::new(2)).unwrap(),
        content.card(CardId::new(3)).unwrap(),
    );
    let mut effects = Effects::default();
    let side = Buff::new(two, 7, None, at(1_000), ContentVersion::FIRST);
    assert_eq!((side.ends, side.side_at), (Some(at(11_000)), Some(at(3_000))));
    assert_eq!(side.on_expiry, Some((CardId::new(1), 50)));
    effects.insert(side, two);
    assert_eq!(
        effects.effects().iter().filter(|effect| effect.active).count(),
        1,
        "the side effect waits"
    );
    assert_eq!(effects.next_due(), Some(at(3_000)));
    effects.start_side_effects(CardId::new(2), at(3_000));
    assert_eq!(effects.effects().iter().filter(|effect| effect.active).count(), 2);

    effects.insert(Buff::new(three, 7, None, at(4_000), ContentVersion::FIRST), three);
    assert_eq!(effects.next_due(), Some(at(4_000)), "a periodic effect acts at once");
    let mut out = [0; 4];
    assert_eq!(effects.take_due(at(4_000), &mut out), 1);
    assert_eq!(effects.next_due(), Some(at(4_000 + MS_PER_INTERVAL)));
    assert_eq!(effects.take_due(at(5_000), &mut out), 0);
    assert_eq!(effects.counts(), (1, 1), "card 2 is good, card 3 bad");

    assert!(effects.remove(CardId::new(2)).is_some());
    assert_eq!(effects.buffs().len(), 1);
    assert!(effects.effects().iter().all(|effect| effect.card == CardId::new(3)));
}

/// A recording's restore puts back the side effects' state and the periodic ticks as they were.
#[test]
fn a_restored_buff_keeps_its_ticks_and_waiting_side_effects() {
    let content = content();
    let two = content.card(CardId::new(2)).unwrap();
    let mut buff = Buff::new(two, 1, None, at(0), ContentVersion::FIRST);
    buff.started = at(500);
    let mut restored = Effects::default();
    restored.restore(buff, two, &[None, None]);
    assert_eq!(restored.buffs(), [buff]);
    assert_eq!(restored.next_due(), Some(at(2_000)), "the side effects still wait");
    assert_eq!(restored.effects().iter().filter(|effect| effect.active).count(), 1);
}
