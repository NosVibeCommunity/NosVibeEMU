//! What a fired effect does to the world, as orders the combat and buffs systems carry out (`docs/spec/combat/buffs.md`
//! §6; plan §8.4): a proc of a hit (`combat::Fired`), a buff's periodic tick, a buff's start. Pure: the systems turn an
//! [`Order`] into their events (`CardApplied`, `HealRequested`, `DamageRequested`).
//!
//! Each action's stable name is its `Display` (`effects::Action`): `apply_card(opponent)`, `restore(hp, flat,
//! holder)`, ... (`docs/spec/stats/api.md` question 4). The actions this phase carries out are those of
//! [`order`]; every other one is inert and counted by its caller.

use effects::{Action, Arg, Bar, Basis, Effect, ExtraHit, Movement, Party, Pool, Value};
use ids::CardId;

/// Who an order lands on, seen from the effect's holder.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Whom {
    /// The holder of the effect.
    Holder,
    /// The other side: the target of the holder's hit, or its attacker when the holder was hit; for a buff, its
    /// caster.
    Opponent,
}

/// An entity's points, for amounts in percent.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Pools {
    /// HP now.
    pub hp: u32,
    /// Maximum HP.
    pub hp_max: u32,
    /// MP now.
    pub mp: u32,
    /// Maximum MP.
    pub mp_max: u32,
}

/// What a fired effect asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Order {
    /// A card put on someone, cast by the holder.
    Apply {
        /// On whom.
        to: Whom,
        /// The card.
        card: CardId,
    },
    /// HP or MP given or taken: the amount's sign says which (positive heals).
    Restore {
        /// Whose.
        to: Whom,
        /// Which pool.
        pool: Pool,
        /// How it is measured.
        basis: Basis,
        /// The amount, resolved.
        amount: i32,
    },
    /// A transformation ended (`AbortTransformation`): the opponent of the holder turns back from its specialist card.
    TurnBack {
        /// Whose.
        to: Whom,
    },
    /// The holder's specialist bar filled (positive) or spent (negative) (D115): a transformed player's only.
    Bar {
        /// Which bar the effect names (one value per transformation holds whichever its card uses).
        bar: Bar,
        /// The amount, resolved.
        amount: i32,
    },
    /// Someone moved by the holder: pulled to it or pushed back from it (`position::pulled_to`, `pushed_to`).
    Move {
        /// Who moves.
        to: Whom,
        /// Pulled or pushed back.
        movement: Movement,
        /// How many cells (at the holder's level).
        cells: Value,
        /// How fast the client slides it (the effect's second value).
        speed: Value,
    },
}

/// The orders of a fired action: none for an action this phase does not carry out (counted by the caller), one or
/// two (an action on both sides).
///
/// Source: the decode table (`docs/spec/combat/effects.md`: each action's party and basis); catalogue §6.3 (the generic
/// actions are code, every special its own file).
#[must_use]
pub fn order(action: Action, effect: &Effect, amount: i32) -> [Option<Order>; 2] {
    let whom = |party: Party| match party {
        Party::Holder => [Some(Whom::Holder), None],
        Party::Opponent | Party::Caster | Party::Killer => [Some(Whom::Opponent), None],
        Party::OpponentAndHolder => [Some(Whom::Opponent), Some(Whom::Holder)],
        // Areas and companions wait for groups and NosMates (Phases 7 and 8).
        Party::Allies | Party::Enemies | Party::Around | Party::Mates | Party::Owner => [None, None],
    };
    match action {
        Action::ApplyCard(party) => {
            let Some(card) = effect.args.card() else {
                return [None, None];
            };
            whom(party).map(|to| to.map(|to| Order::Apply { to, card }))
        }
        Action::Restore(pool, basis, party) => whom(party).map(|to| {
            to.map(|to| Order::Restore {
                to,
                pool,
                basis,
                amount,
            })
        }),
        Action::Damage(basis, party) => whom(party).map(|to| {
            to.map(|to| Order::Restore {
                to,
                pool: Pool::Hp,
                basis,
                amount: amount.saturating_abs().saturating_neg(),
            })
        }),
        // The decode table names no party: "end the target's transformation", the opponent of the attack it fires on.
        Action::AbortTransformation => [Some(Order::TurnBack { to: Whom::Opponent }), None],
        // A card's bar (D115): its holder's. The specialist point pool is not a bar a hit fills (`Bar::SpPoints`: a
        // shell's points on a kill, Phase 7's items).
        Action::Resource(bar) if bar != Bar::SpPoints => [Some(Order::Bar { bar, amount }), None],
        // A pull or a push back moves the opponent (the decode table names no party): its cells first, its speed
        // second. Source: reference server, the special actions "draws enemies" (40.2) and "push back" (40.1).
        Action::Move(movement @ (Movement::Pull | Movement::PushBack)) => {
            let (Arg::Cells(cells), Arg::Param(speed)) = (effect.args.first, effect.args.second) else {
                return [None, None];
            };
            [
                Some(Order::Move {
                    to: Whom::Opponent,
                    movement,
                    cells,
                    speed,
                }),
                None,
            ]
        }
        _ => [None, None],
    }
}

/// The points a restore order gives (positive) or takes (negative) from `pools`, by its basis; `None` for a basis
/// that needs what a hit knows (percent of the damage, of the MP spent) or what is not counted yet (per effect).
///
/// Source: reference server, its recovery handlers (a percent of the maximum, of what is missing, of what is left,
/// truncated toward zero).
#[must_use]
pub fn points(pool: Pool, basis: Basis, amount: i32, pools: Pools) -> Option<i64> {
    let (now, max) = match pool {
        Pool::Hp => (pools.hp, pools.hp_max),
        Pool::Mp => (pools.mp, pools.mp_max),
    };
    let amount = i64::from(amount);
    let pct = |of: u32| amount * i64::from(of) / 100;
    match basis {
        Basis::Flat => Some(amount),
        Basis::PctMax | Basis::PctCasterMax => Some(pct(max)),
        Basis::PctMissing => Some(pct(max.saturating_sub(now))),
        Basis::PctCurrent => Some(pct(now)),
        Basis::PctOfDamage | Basis::PctOfMpSpent | Basis::PerDebuff | Basis::PerBuff => None,
    }
}

/// Whether an extra hit is a dragon's (the +20 blessing's, 54.2–54.5 and 55.5): it hits the target again for a percent
/// of the hit's damage (its amount) and may give its holder a breath buff (council P7B U9).
#[must_use]
pub const fn is_dragon(hit: ExtraHit) -> bool {
    matches!(
        hit,
        ExtraHit::Dragon | ExtraHit::FireDragon | ExtraHit::IceDragon | ExtraHit::MoonDragon | ExtraHit::LightDragon
    )
}

/// A dragon's extra damage: `percent` of the hit's `damage`, rounded down; 0 for a hit without damage.
///
/// Source: reference server, the dragon blessing's hit (`second value × 0.01 × total damage`, truncated; the largest
/// second value of the blessings that fired, never their sum).
#[must_use]
pub fn dragon_damage(damage: i32, percent: i32) -> u32 {
    if damage <= 0 || percent <= 0 {
        return 0;
    }
    u32::try_from(i64::from(damage) * i64::from(percent) / 100).unwrap_or(u32::MAX)
}

/// The card a tattoo's proc applies: the card its effect names plus the tattoo's level.
///
/// Source: reference server, a tattoo's "causes a card" effect (25.1) applies its card's number plus the tattoo's
/// level. Assumed (`docs/spec/stats/sheet.md` question 8).
#[must_use]
pub fn tattoo_card(card: CardId, tattoo_level: u8) -> CardId {
    CardId::new(card.get().saturating_add(u16::from(tattoo_level)))
}

/// The level limit of a resistance effect's first value (`Arg::Level`), resolved at `level`; `None` without one.
#[must_use]
pub fn level_limit(effect: &Effect, level: u16) -> Option<i32> {
    effect.args.both().into_iter().find_map(|arg| match arg {
        Arg::Level(value) => Some(value.resolve(level)),
        _ => None,
    })
}

/// A holder's chance in percent to resist a bad card of `card_level` whose category's resistance is `category`: the
/// sum of its sheet's `debuff_resist.all` and `category` values (totals, and the effects kept apart, each counted only
/// when its level limit reaches the card's level), resolved at the holder's `level`.
///
/// Source: reference server, the resistance check (each "never a bad effect" chance counts for cards up to its
/// level); catalogue §6.4.8 (every bad card goes through it). Ours: the values add (`docs/spec/combat/buffs.md`
/// question 3).
#[must_use]
pub fn debuff_resistance(sheet: &crate::stats::StatSheet, category: effects::StatId, card_level: u8, level: u8) -> i32 {
    use crate::stats::Target;
    let wanted = |target: Target| matches!(target, Target::Stat(stat) if stat == effects::StatId::DebuffResistAll || stat == category);
    let totals = sheet
        .raw_total(effects::StatId::DebuffResistAll)
        .saturating_add(sheet.raw_total(category));
    sheet
        .apart()
        .iter()
        .filter(|entry| wanted(entry.target))
        .filter(|entry| level_limit(&entry.effect, u16::from(level)).is_none_or(|limit| i32::from(card_level) <= limit))
        .fold(totals, |sum, entry| sum.saturating_add(entry.value))
}
