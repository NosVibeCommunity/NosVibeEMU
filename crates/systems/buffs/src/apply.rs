//! A card put on an entity (`docs/spec/combat/buffs.md` §2): `CardApplied` answered.

use crate::{Reads, actions, alive, changed, end, show};
use content::{CardDef, CardSlot, Category, Element};
use effects::{Activation, Effect, EffectKind, StatId};
use game_api::{Buff, Ctx, Entity, Event};
use ids::CardId;
use packets::buffs::BuffEffectShown;

/// What became of a card put on an entity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Landing {
    /// It runs now.
    Landed,
    /// The same card ran: it starts over (its time, its periodic effects, the new caster and level).
    Renewed,
    /// It took the place of another card of its group.
    Replaced(CardId),
    /// A card of its group with a higher level runs: it did not land.
    Outranked(CardId),
    /// The holder resisted it (a bad card).
    Resisted,
    /// It cannot land: no such card, a holder that is gone or dead, or of another element than the card's.
    Refused,
}

impl Landing {
    /// The stable name (`buff.apply`'s answer).
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Landed => "landed",
            Self::Renewed => "renewed",
            Self::Replaced(_) => "replaced",
            Self::Outranked(_) => "outranked",
            Self::Resisted => "resisted",
            Self::Refused => "refused",
        }
    }
}

/// On `CardApplied`.
pub fn on_card_applied(ctx: &mut Ctx<'_>, event: &Event) {
    if let Event::CardApplied {
        target,
        card,
        caster,
        level,
        while_transformed,
        while_companion,
    } = *event
    {
        if while_transformed {
            land_while_transformed(ctx, target, card, caster, level);
        } else if while_companion {
            land_while_companion(ctx, target, card, caster, level);
        } else {
            land(ctx, target, card, caster, level);
        }
    }
}

/// Puts `card` on `target`, cast by `caster` at `level`. In order: the card exists and the holder lives; a card of an
/// element lands only on a holder of that element; a bad card may be resisted; then its group decides (R1): the same
/// card starts over, a card of the group with a higher level stays (this one does not land), any other card of the
/// group is replaced; cards of other groups stack. A card that lands: `bf` to a player holder, `bf_e` for a constant
/// card, its start effects run once, `BuffsChanged`.
///
/// Source: reference server, the buff add handler (element check; the same card removed first; by group: a higher
/// level stays, the same level and card refreshes, anything else replaces; the group rule skipped when either buff is
/// "big", the one-hour item buffs kept on logout); catalogue §2.1 R1; catalogue §6.4.8 (every
/// bad card through the resistance check).
pub fn land(ctx: &mut Ctx<'_>, target: Entity, card: CardId, caster: Option<Entity>, level: u8) -> Landing {
    land_until(ctx, target, card, caster, level, None)
}

/// [`land`] for as long as `target` stays transformed (a card's wings, D114): no end, kept on death, ended on turning
/// back; nothing for a holder that is not a transformed player.
///
/// Source: reference server, the wings' buffs (permanent, removed when the specialist is taken off).
pub fn land_while_transformed(
    ctx: &mut Ctx<'_>,
    target: Entity,
    card: CardId,
    caster: Option<Entity>,
    level: u8,
) -> Landing {
    let transformed = match target {
        Entity::Player(key) => ctx.player(key).is_some_and(|p| p.specialist.is_some()),
        Entity::Monster(_) | Entity::Npc(_) | Entity::Ground(_) | Entity::Mate(_) => false,
    };
    if !transformed {
        return Landing::Refused;
    }
    land_as(ctx, target, card, caster, level, Lifetime::WhileTransformed)
}

/// [`land`] for as long as the companion that grants it stays (a team pet's owner buffs, a transformed partner's card
/// buff, D123, D124): no end, kept on death and on a specialist change, never saved; the companions system ends it
/// (`CardEndRequested`). Nothing for a holder that is not a player.
///
/// Source: reference server, the pet and partner buffs (`BuffFlag.PET`, `BuffFlag.PARTNER`: no duration, added while
/// the pet is in the team or the partner uses its card, removed when it leaves or turns back).
pub fn land_while_companion(
    ctx: &mut Ctx<'_>,
    target: Entity,
    card: CardId,
    caster: Option<Entity>,
    level: u8,
) -> Landing {
    if !matches!(target, Entity::Player(_)) {
        return Landing::Refused;
    }
    land_as(ctx, target, card, caster, level, Lifetime::WhileCompanion)
}

/// [`land`], ending at `ends` rather than after the card's duration (a saved buff started again at an entry).
pub fn land_until(
    ctx: &mut Ctx<'_>,
    target: Entity,
    card: CardId,
    caster: Option<Entity>,
    level: u8,
    ends: Option<game_api::GameTime>,
) -> Landing {
    let lifetime = ends.map_or(Lifetime::Card, Lifetime::Until);
    land_as(ctx, target, card, caster, level, lifetime)
}

/// How long a buff that lands runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Lifetime {
    /// Its card's duration.
    Card,
    /// Until a time (a saved buff started again at an entry).
    Until(game_api::GameTime),
    /// While its holder stays transformed.
    WhileTransformed,
    /// While a companion grants it.
    WhileCompanion,
}

fn land_as(
    ctx: &mut Ctx<'_>,
    target: Entity,
    card: CardId,
    caster: Option<Entity>,
    level: u8,
    lifetime: Lifetime,
) -> Landing {
    let ends = match lifetime {
        Lifetime::Until(ends) => Some(ends),
        Lifetime::Card | Lifetime::WhileTransformed | Lifetime::WhileCompanion => None,
    };
    let now = ctx.now();
    let view = ctx.view::<Reads>();
    let version = view.version();
    let Some(def) = view.card(card) else {
        return Landing::Refused;
    };
    // A saved card started again at an entry lands on a holder who left dead too, when a death keeps it (every saved
    // card): it would have run through the death.
    let restored = ends.is_some() && def.kept_on_death && on_a_map(ctx, target);
    if !(alive(ctx, target) || restored) || !same_element(ctx, target, def.element) {
        return Landing::Refused;
    }
    if def.disposition == content::Disposition::Bad && resisted(ctx, target, def) {
        return Landing::Resisted;
    }
    let Some(effects) = ctx.effects_mut(target) else {
        return Landing::Refused;
    };
    // A saved card (the one-hour item buffs) is out of the group rule: saved cards of one group run side by side, and
    // beside the group's other card; the same card starts over.
    let rival = || {
        effects
            .buffs()
            .iter()
            .find(|buff| buff.group == def.group && !buff.saved)
    };
    let landing = if effects.get(card).is_some() {
        Landing::Renewed
    } else if def.saved {
        Landing::Landed
    } else {
        match rival() {
            Some(other) if other.card_level > def.level => return Landing::Outranked(other.card),
            Some(other) => Landing::Replaced(other.card),
            None => Landing::Landed,
        }
    };
    let mut buff = Buff::new(def, level, caster, now, version);
    if ends.is_some() {
        buff.ends = ends;
    }
    if lifetime == Lifetime::WhileTransformed {
        buff.ends = None;
        buff.while_transformed = true;
    }
    if lifetime == Lifetime::WhileCompanion {
        buff.ends = None;
        buff.while_companion = true;
    }
    if let Landing::Replaced(other) = landing {
        end::end_quietly(ctx, target, other);
    }
    let Some(effects) = ctx.effects_mut(target) else {
        return Landing::Refused;
    };
    effects.insert(buff, def);
    let side_now = effects.get(card).is_some_and(|buff| buff.side_at.is_none());
    show(ctx, target, card, buff.tenths_left(now), level);
    if def.constant {
        constant_effect(ctx, target, def);
    }
    start_effects(ctx, target, caster, level, &def.effects);
    if side_now {
        start_effects(ctx, target, caster, level, &def.side_effects);
    }
    changed(ctx, target);
    landing
}

/// Carries out, once, the effects of `slots` that act when they start (`Activation::OnApply`): a card's effects when
/// it lands, its side effects when their delay is over (at once without one). Each rolls its slot's chance (when not
/// 0) and its proc's chance (when under 100), as a roll under 100 below it.
///
/// Source: reference server, the buff add handler (its first BCards executed when the buff is added) and the BCard
/// tick system (the second BCards executed once when their delay is over); a BCard's handler rolls its own chance
/// (25.1: a card "with a chance").
pub fn start_effects(ctx: &mut Ctx<'_>, target: Entity, caster: Option<Entity>, level: u8, slots: &[CardSlot]) {
    for slot in slots {
        for effect in slot.effect.decoded.effects() {
            start_one(ctx, target, caster, level, slot.chance, effect);
        }
    }
}

/// [`start_effects`] for one effect of a slot of `chance`: nothing unless it acts when it starts.
pub fn start_one(ctx: &mut Ctx<'_>, target: Entity, caster: Option<Entity>, level: u8, chance: i32, effect: &Effect) {
    if effect.when != Activation::OnApply {
        return;
    }
    if chance != 0 && crate::roll(ctx) >= i64::from(chance) {
        return;
    }
    if let EffectKind::Proc { chance, .. } = effect.what {
        let chance = chance.resolve(u16::from(level));
        if chance < 100 && crate::roll(ctx) >= i64::from(chance) {
            return;
        }
    }
    actions::carry_out(ctx, target, caster, effect, level);
}

/// Whether `target` is a player standing on a map, dead or alive.
fn on_a_map(ctx: &Ctx<'_>, target: Entity) -> bool {
    match target {
        Entity::Player(key) => ctx.player(key).is_some_and(|p| p.location().is_some()),
        Entity::Monster(_) | Entity::Npc(_) | Entity::Ground(_) | Entity::Mate(_) => false,
    }
}

/// Whether a card of `element` may land on `target`: a card without one on anyone, else only on a holder of that
/// element (a player's fairy's, a monster's own, a mate's sheet's: its monster's, or its partner card's while
/// transformed).
///
/// Source: reference server, the buff add handler (a card whose element is not neutral is skipped unless the entity's
/// element is the card's).
fn same_element(ctx: &mut Ctx<'_>, target: Entity, element: Option<Element>) -> bool {
    let Some(element) = element.filter(|element| *element != Element::Neutral) else {
        return true;
    };
    let own = match target {
        Entity::Player(key) => ctx
            .player(key)
            .and_then(|p| p.stats.sheet.fairy())
            .map(|fairy| fairy.element),
        Entity::Monster(key) => {
            let Some(vnum) = ctx.monster(key).map(|m| m.vnum) else {
                return false;
            };
            ctx.monster_sheet::<Reads>(vnum).map(|sheet| sheet.element)
        }
        Entity::Mate(key) => ctx
            .world()
            .mate_sheet(key)
            .and_then(rules::stats::StatSheet::fairy)
            .map(|fairy| fairy.element),
        Entity::Npc(_) | Entity::Ground(_) => None,
    };
    own == Some(element)
}

/// Whether `target` resists a bad card: its debuff resistance against the card's category (`debuff_resist.all` plus
/// the category's), counting only the effects whose level limit reaches the card's level, as a chance in percent.
///
/// Source: reference server, the resistance check (the "never bad effect" chances by category, each up to a card
/// level); catalogue §6.4.8. Ours: the chances add (`buffs.md` question 3).
fn resisted(ctx: &mut Ctx<'_>, target: Entity, def: &CardDef) -> bool {
    let category = match def.category {
        Category::None => StatId::DebuffResistGeneral,
        Category::Magic => StatId::DebuffResistMagic,
        Category::Poison => StatId::DebuffResistPoison,
        Category::Disease => StatId::DebuffResistDisease,
    };
    let (sheet, level) = match target {
        Entity::Player(key) => match ctx.player(key) {
            Some(p) => (Some(&p.stats.sheet), p.levels.level),
            None => return false,
        },
        Entity::Monster(_) => (ctx.effects(target).and_then(|effects| effects.overlay.as_deref()), 1),
        // A mate's resistances are its sheet's (its monster's, its partner's gear and card, its buffs), at its level.
        Entity::Mate(key) => match ctx.world().mate_record(key) {
            Some((mate, record)) => (mate.sheet.as_deref(), record.level),
            None => return false,
        },
        Entity::Npc(_) | Entity::Ground(_) => return false,
    };
    let Some(sheet) = sheet else {
        return false;
    };
    let chance = rules::procs::debuff_resistance(sheet, category, def.level, level);
    chance > 0 && crate::roll(ctx) < i64::from(chance)
}

/// `bf_e` to the holder's instance for a constant card: with time 0, then with its duration in milliseconds.
///
/// Source: reference server, a constant card's effect broadcast twice when it lands.
fn constant_effect(ctx: &mut Ctx<'_>, target: Entity, def: &CardDef) {
    let (Some(entity), Some(instance)) = (entity_ref(ctx, target), instance_of(ctx, target)) else {
        return;
    };
    let duration = u64::try_from(def.duration).unwrap_or(0) * 100;
    for time in [0, duration] {
        ctx.broadcast(
            game_api::Audience::Instance(instance),
            &BuffEffectShown {
                entity,
                card: def.id.get(),
                time,
            },
        );
    }
}

/// How packets name an entity.
pub fn entity_ref(ctx: &Ctx<'_>, entity: Entity) -> Option<packets::entity::EntityRef> {
    use packets::entity::EntityRef;
    match entity {
        Entity::Player(key) => ctx.player(key).map(|p| EntityRef::player(p.character())),
        Entity::Monster(key) => ctx.monster(key).map(|m| EntityRef::monster(m.client_id().get())),
        Entity::Mate(key) => ctx.mate(key).map(|m| EntityRef::npc(m.client_id().get())),
        Entity::Npc(_) | Entity::Ground(_) => None,
    }
}

/// The instance an entity stands on.
pub fn instance_of(ctx: &Ctx<'_>, entity: Entity) -> Option<game_api::MapInstanceId> {
    match entity {
        Entity::Player(key) => ctx.player(key).and_then(game_api::Player::instance),
        Entity::Monster(key) => Some(key.instance()),
        Entity::Npc(key) => Some(key.instance()),
        Entity::Ground(key) => Some(key.instance()),
        Entity::Mate(key) => Some(key.instance()),
    }
}
