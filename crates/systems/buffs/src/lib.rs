//! Buffs and the effect engine at run time (task 5.7; `docs/spec/combat/buffs.md`).
//!
//! - [`apply`]: `CardApplied` answered: the card's element and the debuff resistance first, then its group (R1): the
//!   same card again starts over, a higher level of the group stays, any other card of the group is replaced, other
//!   groups stack. Its start effects run once; `bf` to a player holder.
//! - [`end`]: a buff ends (its time ran out, a death, a specialist change, a game master): `bf` with time 0, the card
//!   that may follow it.
//! - [`tick`]: the map tick runs every buff deadline of the instance's players and monsters (an end, side effects that
//!   start, a periodic effect's tick): deadlines are data on the entity ([`game_api::Effects`]), as combat's are, so a
//!   recording keeps them.
//! - [`actions`]: what a buff's start or periodic effect does: a card applied, HP or MP given or taken, through the
//!   combat system's events (`rules::procs`).
//! - [`saved`]: the buffs that survive a logout (`saved` cards), kept in the character's progress and started again at
//!   the next entry.
//! - [`commands`]: `buff.apply` (`$buff`).
//!
//! A player's buffs enter its sheet (the stats system rebuilds it on `BuffsChanged`); a monster's make its overlay,
//! rebuilt here on every change, which the damage pipeline adds to its kind's shared sheet (D88).
//!
//! **No allocation once warm** on landing, ending or ticking: an entity's lists keep their capacity, packets go through
//! the engine's buffers, the overlay's sheet refills its own buffers. A monster's first buff allocates its entry.

pub mod actions;
pub mod apply;
pub mod commands;
pub mod end;
pub mod saved;
pub mod tick;

use game_api::{Ctx, Entity, EventKind, Registrar};
use packets::buffs::{BuffCell, BuffShown};
use packets::entity::EntityRef;

/// The system's name in the registry.
pub const NAME: &str = "buffs";

content::declare_reads!(
    /// What the buffs system reads. A card is read when it lands: its slots are copied onto the entity and read from
    /// there until it ends, so a running buff keeps the version it started with (D51, `buffs.md` §1).
    pub struct Reads {
        Cards: ReadAtUse,           // a card's group, level, duration, slots, marks, the card on expiry
        Monsters: ReadAtUse,        // a monster's level and element (its overlay, a card's element)
        SpecialistRules: ReadAtUse, // the buffs a transformed card keeps (its wings design, upgrade, blessing)
        Texts: ReadAtUse,           // a card's name in `buff.apply`'s and `buff.search`'s answers
    }
);

/// Registers the buffs system: its reads, subscribers, tick and commands.
pub fn register(r: &mut Registrar<'_>) {
    r.reads::<Reads>();
    r.on(EventKind::CardApplied, apply::on_card_applied);
    r.on(EventKind::CardEndRequested, end::on_end_requested);
    r.on(EventKind::Died, end::on_died);
    r.on(EventKind::Transformed, end::on_specialist_change);
    r.on(EventKind::TurnedBack, end::on_specialist_change);
    r.on(EventKind::ItemChanged, end::on_card_changed);
    r.on(EventKind::EnteredWorld, saved::on_entered);
    r.tick(tick::tick);
    commands::register(r);
}

/// `bf` to a player holder: the buff of `card` with `tenths` left (0: it ended), cast at `level`. Nothing for a
/// monster: its buffs show in `st` (`ncif`).
///
/// Source: reference server, the buff packet sent to the holder's session when a buff lands, is refreshed or ends.
pub fn show(ctx: &mut Ctx<'_>, holder: Entity, card: ids::CardId, tenths: u64, level: u8) {
    let Entity::Player(player) = holder else {
        return;
    };
    let Some(character) = ctx.player(player).map(game_api::Player::character) else {
        return;
    };
    ctx.send(
        player,
        &BuffShown {
            entity: EntityRef::player(character),
            buff: BuffCell {
                charge: 0,
                card: card.get(),
                time: tenths,
            },
            level,
        },
    );
}

/// Whether an entity lives: a player in the world, on a map and not dead; a monster with HP.
#[must_use]
pub fn alive(ctx: &Ctx<'_>, entity: Entity) -> bool {
    match entity {
        Entity::Player(key) => ctx
            .player(key)
            .is_some_and(|p| !p.fight.is_dead() && p.location().is_some()),
        Entity::Monster(key) => ctx.monster(key).is_some_and(|m| m.hp > 0),
        Entity::Mate(key) => ctx
            .world()
            .mate_record(key)
            .is_some_and(|(_, record)| record.is_alive()),
        Entity::Npc(_) | Entity::Ground(_) => false,
    }
}

/// After a change of an entity's buffs: a monster's overlay is rebuilt (its level from its kind's sheet), a player's
/// saved buffs are written to its progress, and `BuffsChanged` goes out (the stats system rebuilds a player's sheet).
pub fn changed(ctx: &mut Ctx<'_>, entity: Entity) {
    match entity {
        Entity::Monster(key) => {
            let level = ctx
                .monster(key)
                .map(|m| m.vnum)
                .and_then(|vnum| ctx.monster_sheet::<Reads>(vnum).map(|sheet| sheet.level))
                .unwrap_or(1);
            if let Some(effects) = ctx.effects_mut(entity) {
                effects.rebuild_overlay(level);
            }
        }
        Entity::Player(player) => saved::sync(ctx, player),
        // A mate's buffs are never saved; its sheet follows `BuffsChanged` (task 6.5).
        Entity::Mate(_) => {}
        Entity::Npc(_) | Entity::Ground(_) => return,
    }
    ctx.emit(game_api::Event::BuffsChanged { entity });
}

/// A roll from 0 to 99 of the shard's generator (a chance in percent holds when the roll is under it).
pub fn roll(ctx: &mut Ctx<'_>) -> i64 {
    i64::try_from(ctx.rng().below(100)).unwrap_or(i64::MAX)
}
