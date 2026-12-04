//! Decoding by server id and container (catalogue §4): the sign selects the row, the container decides when it acts.

use effects::{
    Action, Activation, Arg, BCardId, CardBlock, CastTarget, CastType, Condition, Container, DecodeError, EffectKind,
    Inert, Party, RawBCard, Reference, Scale, StatId, TriggerEvent, Value, Verification, WornSide, decode,
};
use ids::CardId;

fn raw(kind: u8, sub: u8, first: i32, second: i32) -> RawBCard {
    RawBCard::flat(BCardId::new(kind, sub).expect("in the client's table"), first, second)
}

fn worn(cast: u8, side: WornSide) -> Container {
    Container::Worn {
        cast: CastType::from_code(cast),
        side,
    }
}

fn one(raw: RawBCard, container: Container) -> effects::Effect {
    *decode(raw, container).expect("decodes").effect()
}

/// 3.1: flat attack; `x2` (a negative stored value) lowers it. Passive on a worn item, for the cast on a skill.
#[test]
fn flat_attack_is_a_stat_and_x2_lowers_it() {
    let effect = one(raw(3, 1, 20, 0), worn(0, WornSide::Attack));
    assert_eq!(
        effect.what,
        EffectKind::Stat {
            stat: StatId::AttackFlatAll,
            op: effects::Op::Add,
            value: Value::Flat(20)
        }
    );
    assert_eq!(effect.when, Activation::Passive);
    assert_eq!(effect.condition, Condition::None);
    let lowered = one(
        raw(3, 1, -20, 0),
        Container::Card {
            block: CardBlock::Effects,
            interval: 0,
        },
    );
    assert_eq!(
        lowered.what,
        EffectKind::Stat {
            stat: StatId::AttackFlatAll,
            op: effects::Op::Add,
            value: Value::Flat(-20)
        }
    );
    let on_skill = one(raw(3, 1, 20, 0), Container::Skill { cast: CastType::Attack });
    assert_eq!(on_skill.when, Activation::Cast(CastTarget::Target));
}

/// Catalogue §4.1: `x2` is its own row, never "minus x1": 44.2 is attack % and its `x2` defence % (both raise);
/// 107.5 dodge % and hit rate %; 121.3 water energy and all resistances while a card is active.
#[test]
fn x2_rows_mean_what_their_own_row_says() {
    let card = Container::Card {
        block: CardBlock::Effects,
        interval: 0,
    };
    let attack = one(raw(44, 2, 10, 0), card);
    assert!(matches!(
        attack.what,
        EffectKind::Damage {
            bucket: effects::Bucket::TotalCommon,
            value: Value::Flat(10),
            ..
        }
    ));
    let defence = one(raw(44, 2, -10, 0), card);
    assert!(matches!(
        defence.what,
        EffectKind::Damage {
            bucket: effects::Bucket::DefencePct,
            value: Value::Flat(10),
            ..
        }
    ));
    let hit = one(raw(107, 5, -8, 0), card);
    assert!(matches!(
        hit.what,
        EffectKind::Stat {
            stat: StatId::HitPct,
            value: Value::Flat(8),
            ..
        }
    ));
    let resist = one(raw(121, 3, -15, 700), card);
    assert!(matches!(
        resist.what,
        EffectKind::Stat {
            stat: StatId::ResistanceAll,
            value: Value::Flat(15),
            ..
        }
    ));
    assert_eq!(resist.condition, Condition::HolderHasCard);
    assert_eq!(resist.args.card(), Some(CardId::new(700)));
}

/// 25.1, the core proc: f % chance of card s. On a worn item the slot's cast type picks who gets it and the side of
/// the slot when (reference server trigger dispatch); on a consumable on use; on a card at its start or every
/// interval; on a skill for the cast. `x2` removes the card.
#[test]
fn the_card_proc_follows_its_container() {
    let weapon = one(raw(25, 1, 5, 123), worn(1, WornSide::Attack));
    assert_eq!(weapon.when, Activation::Trigger(TriggerEvent::Attack));
    assert_eq!(
        weapon.what,
        EffectKind::Proc {
            chance: Value::Flat(5),
            action: Action::ApplyCard(Party::Opponent)
        }
    );
    assert_eq!(weapon.args.card(), Some(CardId::new(123)));

    let armour = one(raw(25, 1, 3, 123), worn(2, WornSide::Defence));
    assert_eq!(armour.when, Activation::Trigger(TriggerEvent::Defend));
    assert_eq!(
        armour.what,
        EffectKind::Proc {
            chance: Value::Flat(3),
            action: Action::ApplyCard(Party::Holder)
        }
    );

    assert_eq!(
        one(raw(25, 1, 100, 123), Container::Consumable).when,
        Activation::OnApply
    );
    let card = |interval| Container::Card {
        block: CardBlock::SideEffects,
        interval,
    };
    assert_eq!(one(raw(25, 1, 100, 123), card(0)).when, Activation::OnApply);
    assert_eq!(
        one(raw(25, 1, 100, 123), card(3)).when,
        Activation::Periodic { every: 3 }
    );

    let around = one(
        raw(25, 1, 100, 123),
        Container::Skill {
            cast: CastType::AllTargets,
        },
    );
    assert_eq!(around.when, Activation::Cast(CastTarget::AllAround));
    assert_eq!(
        around.what,
        EffectKind::Proc {
            chance: Value::Flat(100),
            action: Action::ApplyCard(Party::Around)
        }
    );

    let removed = one(raw(25, 1, -100, 123), Container::Consumable);
    assert!(matches!(
        removed.what,
        EffectKind::Proc {
            action: Action::RemoveCard(_),
            ..
        }
    ));
    let decoded = decode(raw(25, 1, 5, 123), worn(1, WornSide::Attack)).expect("decodes");
    assert_eq!(
        decoded.references().collect::<Vec<_>>(),
        [Reference::Card(CardId::new(123))]
    );
}

/// Catalogue §0: odd `basic_effects` slots act when the monster attacks, even ones when it is attacked;
/// `card_effects` slot 1 on its first attack, the others on death; `mode_effects` when its mode starts.
#[test]
fn monster_slots_act_by_their_number() {
    let slot = |slot| Container::MonsterBasic {
        slot,
        cast: CastType::Attack,
    };
    assert_eq!(
        one(raw(5, 1, 5, 0), slot(1)).when,
        Activation::Trigger(TriggerEvent::Attack)
    );
    assert_eq!(
        one(raw(5, 1, 5, 0), slot(2)).when,
        Activation::Trigger(TriggerEvent::Defend)
    );
    let card = |slot| Container::MonsterCard {
        slot,
        cast: CastType::SelfCast,
    };
    assert_eq!(
        one(raw(3, 1, 5, 0), card(1)).when,
        Activation::Trigger(TriggerEvent::FirstAttack)
    );
    assert_eq!(
        one(raw(3, 1, 5, 0), card(2)).when,
        Activation::Trigger(TriggerEvent::Death)
    );
    let mode = Container::MonsterMode {
        cast: CastType::SelfCast,
    };
    assert_eq!(
        one(raw(1, 1, 0, 0), mode).when,
        Activation::Trigger(TriggerEvent::ModeStart)
    );
}

/// Sub-types that name their trigger fire on it whatever the container (8.1 soft damage on attack).
#[test]
fn self_describing_triggers_keep_their_event() {
    let soft = one(raw(8, 1, 10, 30), worn(0, WornSide::Attack));
    assert_eq!(soft.when, Activation::Trigger(TriggerEvent::Attack));
    assert_eq!(
        soft.what,
        EffectKind::Proc {
            chance: Value::Flat(10),
            action: Action::ModifyHit(effects::Bucket::BaseSoft)
        }
    );
    assert_eq!(soft.args.amount(), Some(Value::Flat(30)));
    let lowered = one(raw(8, 1, -10, 30), worn(0, WornSide::Attack));
    assert_eq!(lowered.args.amount(), Some(Value::Flat(-30)));
}

/// 33.5 raises max HP and max MP: two effects from one slot.
#[test]
fn one_slot_can_mean_two_effects() {
    let decoded = decode(
        raw(33, 5, 300, 0),
        Container::Card {
            block: CardBlock::Effects,
            interval: 0,
        },
    )
    .expect("decodes");
    let stats: Vec<_> = decoded
        .effects()
        .map(|effect| match effect.what {
            EffectKind::Stat { stat, .. } => stat,
            other => panic!("not a stat: {other:?}"),
        })
        .collect();
    assert_eq!(stats, [StatId::HpMaxPct, StatId::MpMaxPct]);
}

/// Values keep their stored scale: the caster's or holder's level resolves them later.
#[test]
fn scaled_values_stay_scaled() {
    let raw = RawBCard {
        first_scale: Scale::Level,
        ..raw(3, 1, 8, 0)
    };
    let effect = one(
        raw,
        Container::Card {
            block: CardBlock::Effects,
            interval: 0,
        },
    );
    assert_eq!(effect.args.first, Arg::Amount(Value::PerLevel(8)));
}

/// A value typed as an id that is not one refuses the content.
#[test]
fn bad_references_are_refused() {
    let too_big = decode(raw(25, 1, 5, 70_000), Container::Consumable);
    assert!(matches!(
        too_big,
        Err(DecodeError::BadReference {
            position: 2,
            value: 70_000,
            ..
        })
    ));
    let scaled = RawBCard {
        second_scale: Scale::Level,
        ..raw(25, 1, 5, 12)
    };
    assert!(matches!(
        decode(scaled, Container::Consumable),
        Err(DecodeError::BadReference { .. })
    ));
}

/// What no source explains decodes inert and unknown, never refused (catalogue §6.1: 61.1).
#[test]
fn unknown_meanings_are_inert() {
    let decoded = decode(
        raw(61, 1, 0, 0),
        Container::Skill {
            cast: CastType::SelfCast,
        },
    )
    .expect("decodes");
    assert_eq!(decoded.effect().what, EffectKind::Inert(Inert::Unknown));
    assert_eq!(decoded.status(), Verification::Unknown);
}

fn card(interval: u16) -> Container {
    Container::Card {
        block: CardBlock::Effects,
        interval,
    }
}

/// Carved rune powers (105.x, 106.x, 116.x, 117.x, both signs): the rune data stores the card the power applies as
/// the second value (`docs/spec/content/format.md`, `upgrades/runes.toml`), so it is a reference content checks.
#[test]
fn rune_powers_name_their_card() {
    for kind in [105, 106, 116, 117] {
        for sub in 1..=5 {
            for first in [3, -3] {
                let decoded = decode(raw(kind, sub, first, 1900), Container::Rune).expect("decodes");
                assert_eq!(
                    decoded.references().collect::<Vec<_>>(),
                    [Reference::Card(CardId::new(1900))],
                    "{kind}.{sub} ({first})"
                );
            }
        }
    }
}

/// 104.2 and 104.5 are auras: every 1.5 s while held, whatever interval the slot stores (client texts "every 1.5
/// seconds"; card 1482 stores none and applies card 1483 around it).
#[test]
fn auras_tick_every_one_and_a_half_seconds() {
    for sub in [2, 5] {
        for first in [3, -3] {
            for interval in [0, 4] {
                let effect = one(raw(104, sub, first, 1483), card(interval));
                assert_eq!(
                    effect.when,
                    Activation::Every { ms: 1_500 },
                    "104.{sub} ({first}, {interval})"
                );
            }
        }
    }
    let worn_aura = one(raw(104, 5, 3, 1483), worn(0, WornSide::Passive));
    assert_eq!(worn_aura.when, Activation::Every { ms: 1_500 });
}

/// 104.3 summons one monster when hit, its `x2` two.
#[test]
fn the_double_summon_summons_two() {
    let summon = |first| match one(raw(104, 3, first, 2000), card(0)).what {
        EffectKind::Proc { action, .. } => action,
        other => panic!("not a proc: {other:?}"),
    };
    assert_eq!(summon(5), Action::Summon(effects::Summon::Monster));
    assert_eq!(summon(-5), Action::Summon(effects::Summon::Two));
}

/// 97.1: the chance scales with the holder's HP, current (`x1`) or missing (`x2`); the stored value is the factor,
/// never a flat chance (skill 650: 97.12 with 40, no chance at full HP).
#[test]
fn hp_scaled_card_chances_keep_their_scaling() {
    let skill = Container::Skill { cast: CastType::Attack };
    for (first, basis) in [(40, effects::Basis::PctCurrent), (-40, effects::Basis::PctMissing)] {
        let effect = one(raw(97, 1, first, 726), skill);
        assert_eq!(
            effect.what,
            EffectKind::Proc {
                chance: Value::Flat(100),
                action: Action::ApplyCardByHp(basis)
            }
        );
        assert_eq!(effect.args.first, Arg::Param(Value::Flat(40)));
        assert_eq!(effect.args.second, Arg::Card(CardId::new(726)));
    }
}

/// 77.4 heals by the caster's max HP; its `x2` skips the caster (the reference server's heal handler).
#[test]
fn the_heal_without_the_caster_skips_it() {
    let skill = Container::Skill {
        cast: CastType::AllTargets,
    };
    assert_eq!(one(raw(77, 4, 10, 0), skill).condition, Condition::None);
    assert_eq!(one(raw(77, 4, -10, 0), skill).condition, Condition::TargetNotCaster);
}

/// 128.5: `x1` dodges the next attacks, `x2` makes the next attacks hit (card 4390 has both).
#[test]
fn dodge_next_and_hit_next_are_apart() {
    assert_eq!(
        one(raw(128, 5, 100, 1), card(0)).what,
        EffectKind::Special(effects::SpecialId::DodgeNext)
    );
    assert_eq!(
        one(raw(128, 5, -100, 1), card(0)).what,
        EffectKind::Special(effects::SpecialId::HitNext)
    );
}

/// Sub-types whose `x2` is another mechanic decode to their own special, never the `x1` one (catalogue §1: 23.5 MP
/// pool, 55.1 and 61.4 by damage taken, 62.5 bad effects, 131.3 damage dealt).
#[test]
fn x2_specials_that_differ_have_their_own_id() {
    use effects::SpecialId as Sp;
    let special = |kind, sub, first, second| match one(raw(kind, sub, first, second), card(0)).what {
        EffectKind::Special(special) => special,
        other => panic!("not a special: {other:?}"),
    };
    assert_eq!(special(23, 5, 100, 20), Sp::FoodPool);
    assert_eq!(special(23, 5, -100, 20), Sp::FoodPoolMp);
    assert_eq!(special(61, 4, 3, 10), Sp::EndsAfterHits);
    assert_eq!(special(61, 4, -3, 10), Sp::EndsAfterDamage);
    assert_eq!(special(55, 1, -10, 3), Sp::EndsAfterDamage);
    assert_eq!(special(62, 5, 3, 0), Sp::TargetEffectLevel);
    assert_eq!(special(62, 5, -3, 0), Sp::TargetDebuffLevel);
    assert_eq!(special(131, 3, 10, 20), Sp::StoredDamageOnExpiry);
    assert_eq!(special(131, 3, -10, 20), Sp::StoredDealtOnExpiry);
}
