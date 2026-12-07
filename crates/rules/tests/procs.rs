//! What fired effects ask for (`rules::procs`) and the buff sheet source (`docs/spec/combat/buffs.md` §3, §6).

use effects::{BCardId, Basis, CardBlock, Container, Effect, EffectKind, Pool, RawBCard, Scale, StatId};
use ids::{CardId, CellonOptionId, EquipSlot, RuneId, ShellOptionId, SkillVnum};
use rules::procs::{Order, Pools, Whom, debuff_resistance, order, points, tattoo_card};
use rules::stats::{BuffSlot, Gear, Source, StatSheet, WornItem};

/// The first effect of a card slot `kind.sub` with `first` and `second`.
fn card_effect(kind: u8, sub: u8, first: i32, second: i32, scale: Scale, interval: u16) -> Effect {
    let raw = RawBCard {
        id: BCardId::new(kind, sub).expect("a client BCard"),
        first,
        second,
        first_scale: scale,
        second_scale: Scale::Flat,
    };
    let container = Container::Card {
        block: CardBlock::Effects,
        interval,
    };
    *effects::decode(raw, container)
        .expect("it decodes")
        .effects()
        .next()
        .expect("one effect")
}

/// Running buffs as the sheet reads them.
struct Buffs(Vec<BuffSlot>);

impl Gear for Buffs {
    fn worn(&self, _: EquipSlot) -> Option<WornItem> {
        None
    }
    fn shell_line(&self, _: EquipSlot, _: usize) -> Option<(ShellOptionId, i32, u8)> {
        None
    }
    fn rune_line(&self, _: EquipSlot, _: usize) -> Option<(RuneId, u8)> {
        None
    }
    fn cellon_line(&self, _: EquipSlot, _: usize) -> Option<(CellonOptionId, i32)> {
        None
    }
    fn tattoo(&self, _: usize) -> Option<(SkillVnum, u8)> {
        None
    }
    fn buff(&self, index: usize) -> Option<BuffSlot> {
        self.0.get(index).copied()
    }
}

/// Source: catalogue §0 and plan §8.4: a buff's level-scaled values resolve with its caster's level, not the
/// holder's.
#[test]
fn a_buff_resolves_with_its_casters_level_and_names_its_card() {
    let attack = card_effect(3, 1, 2, 0, Scale::Level, 0);
    let buffs = Buffs(vec![BuffSlot {
        card: CardId::new(9),
        level: 30,
        slot: 0,
        effect: attack,
    }]);
    let mut overlay = StatSheet::new();
    overlay.rebuild_overlay(1, &buffs);
    assert_eq!(overlay.total(StatId::AttackFlatAll), 60);
    let source = overlay.contributions().first().expect("one contribution").source;
    assert_eq!(
        source,
        Source::Buff {
            card: CardId::new(9),
            level: 30,
            effect: 0
        }
    );
    assert_eq!(source.kind_name(), "buff");
}

/// Source: decode table, 22.12 (`restore(hp, flat, holder)`, -amount): a bleeding takes HP from its holder.
#[test]
fn a_bleeding_orders_hp_taken_from_its_holder() {
    let bleeding = card_effect(22, 1, -3, 0, Scale::Flat, 1);
    assert!(matches!(bleeding.when, effects::Activation::Periodic { every: 1 }));
    let EffectKind::Proc { action, .. } = bleeding.what else {
        panic!("a proc: {bleeding:?}");
    };
    let amount = bleeding.args.amount().map_or(0, |value| value.resolve(1));
    assert_eq!(
        order(action, &bleeding, amount),
        [
            Some(Order::Restore {
                to: Whom::Holder,
                pool: Pool::Hp,
                basis: Basis::Flat,
                amount: -3,
            }),
            None
        ]
    );
}

/// Source: reference server, its recovery handlers (a percent of the maximum, of what is missing, of what is left).
#[test]
fn restore_points_by_basis() {
    let pools = Pools {
        hp: 300,
        hp_max: 1_000,
        mp: 50,
        mp_max: 200,
    };
    assert_eq!(points(Pool::Hp, Basis::Flat, -7, pools), Some(-7));
    assert_eq!(points(Pool::Hp, Basis::PctMax, 10, pools), Some(100));
    assert_eq!(points(Pool::Hp, Basis::PctMissing, 10, pools), Some(70));
    assert_eq!(points(Pool::Mp, Basis::PctCurrent, 50, pools), Some(25));
    assert_eq!(points(Pool::Hp, Basis::PctOfDamage, 10, pools), None);
}

/// Source: reference server, a tattoo's card is offset by its level (`docs/spec/stats/sheet.md` question 8).
#[test]
fn a_tattoo_offsets_its_card_by_its_level() {
    assert_eq!(tattoo_card(CardId::new(100), 3), CardId::new(103));
}

/// Source: reference server, the resistance check: a "never a bad effect" chance counts for cards up to its level.
#[test]
fn a_debuff_resistance_counts_up_to_its_level() {
    // 45.12 (the client's negative first value selects it): up to level 5, a chance of 30.
    let resist = card_effect(45, 1, -5, 30, Scale::Flat, 0);
    let buffs = Buffs(vec![BuffSlot {
        card: CardId::new(9),
        level: 1,
        slot: 0,
        effect: resist,
    }]);
    let mut sheet = StatSheet::new();
    sheet.rebuild_overlay(1, &buffs);
    let general = StatId::DebuffResistGeneral;
    let chance = debuff_resistance(&sheet, general, 5, 1);
    let above = debuff_resistance(&sheet, general, 6, 1);
    assert_eq!(chance, 30, "{resist:?} {:?}", sheet.apart());
    assert_eq!(above, 0);
}

/// Source: decode table, 84.51 (`abort_transformation`, on attack): the opponent of the attack turns back from its
/// specialist card (D107; `docs/spec/specialists/transformation.md` §3).
#[test]
fn an_abort_transformation_orders_the_opponent_to_turn_back() {
    let raw = RawBCard {
        id: BCardId::new(84, 5).expect("a client BCard"),
        first: 50,
        second: 3,
        first_scale: Scale::Flat,
        second_scale: Scale::Flat,
    };
    let container = Container::Card {
        block: CardBlock::Effects,
        interval: 0,
    };
    let decoded = effects::decode(raw, container).expect("it decodes");
    let abort = decoded.effects().next().expect("one effect");
    let EffectKind::Proc { action, .. } = abort.what else {
        panic!("a proc: {abort:?}");
    };
    assert_eq!(
        order(action, abort, 0),
        [Some(Order::TurnBack { to: Whom::Opponent }), None]
    );
}

/// D115: a bar action fills or spends its holder's bar (a transformed player's: the combat and buffs systems check);
/// the specialist point pool is not a bar a hit fills. 60.21 is "the rage bar increased".
#[test]
fn a_bar_action_orders_its_holders_bar() {
    use effects::{Action, Bar};
    let rage = card_effect(60, 2, 5, 0, Scale::Flat, 0);
    let EffectKind::Proc { action, .. } = rage.what else {
        panic!("a proc: {rage:?}");
    };
    assert_eq!(action, Action::Resource(Bar::Rage));
    assert_eq!(
        order(action, &rage, 5),
        [
            Some(Order::Bar {
                bar: Bar::Rage,
                amount: 5
            }),
            None
        ]
    );
    assert_eq!(
        order(Action::Resource(Bar::Heat), &rage, -3),
        [
            Some(Order::Bar {
                bar: Bar::Heat,
                amount: -3
            }),
            None
        ]
    );
    assert_eq!(order(Action::Resource(Bar::SpPoints), &rage, 5), [None, None]);
}

/// Council P7B U9: a dragon's extra damage is its percent of the hit's damage, rounded down, and only the dragons count
/// as the blessing's hit.
///
/// Source: reference server, the dragon blessing's hit (`second value × 0.01 × total damage`, truncated).
#[test]
fn a_dragon_hits_for_its_percent_of_the_damage() {
    use effects::ExtraHit;
    use rules::procs::{dragon_damage, is_dragon};
    assert_eq!(dragon_damage(101, 50), 50);
    assert_eq!(dragon_damage(1000, 70), 700);
    assert_eq!((dragon_damage(0, 70), dragon_damage(100, 0)), (0, 0));
    assert!(is_dragon(ExtraHit::MoonDragon) && is_dragon(ExtraHit::LightDragon));
    assert!(!is_dragon(ExtraHit::SecondBasic));
}
