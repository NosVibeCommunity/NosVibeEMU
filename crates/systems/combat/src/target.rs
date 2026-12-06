//! The target window (`docs/spec/combat/hits.md` §7): `ncif` answered with `st`.

use crate::cast::resolve;
use crate::hit;
use game_api::{Ctx, Entity, PacketError, PlayerKey};
use packets::combat::{Status, StatusBuff, StatusBuffs, TargetInfo};
use packets::entity::EntityRef;
use rules::stats::MonsterSheet;
use std::borrow::Cow;

/// `ncif <type> <id>`: `st` for a living player or monster on the player's instance, other than itself and one it sees
/// (not an invisible game master: presence's rule, `docs/spec/world/visibility.md`), with its running buffs (card
/// and caster level, in the order they landed; `docs/spec/combat/buffs.md` §4).
///
/// Source: reference server, the target information handler (nothing for the player itself, the dead, or an entity not
/// there) and the status generator; the invisible game master is ours (its `in` was never sent, so it answers as
/// one not there).
///
/// # Errors
/// [`PacketError::Malformed`] when the line is not an `ncif`; [`PacketError::NotNow`] when nothing is answered.
pub fn target_info(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let packet: TargetInfo = game_api::decode(line)?;
    let instance = ctx
        .player(player)
        .and_then(game_api::Player::instance)
        .ok_or(PacketError::NotNow)?;
    let entity = resolve(ctx, instance, packet.target).ok_or(PacketError::NotNow)?;
    let mut status = match entity {
        Entity::Player(key) if key != player => {
            let (hp_max, mp_max) = hit::maxima_of_player(ctx, key);
            let p = ctx
                .player(key)
                .filter(|p| !p.fight.is_dead() && !p.flags.invisible)
                .ok_or(PacketError::NotNow)?;
            status(
                EntityRef::player(p.character()),
                (p.levels.level, p.levels.hero),
                (p.hp, hp_max),
                (p.mp, mp_max),
            )
        }
        Entity::Monster(key) => {
            let (hp_max, mp_max) = hit::maxima_of_monster(ctx, key).ok_or(PacketError::NotNow)?;
            let vnum = ctx.monster(key).ok_or(PacketError::NotNow)?.vnum;
            let level = ctx.monster_sheet::<crate::Reads>(vnum).map_or(0, |sheet| sheet.level);
            let m = ctx.monster(key).filter(|m| m.hp > 0).ok_or(PacketError::NotNow)?;
            status(
                EntityRef::monster(m.client_id().get()),
                (level, 0),
                (m.hp, hp_max),
                (m.mp, mp_max),
            )
        }
        Entity::Player(_) | Entity::Npc(_) | Entity::Ground(_) | Entity::Mate(_) => return Err(PacketError::NotNow),
    };
    let buffs: Vec<StatusBuff> = ctx
        .effects(entity)
        .map(|effects| {
            effects
                .buffs()
                .iter()
                .map(|buff| StatusBuff {
                    card: buff.card.get(),
                    level: buff.level,
                })
                .collect()
        })
        .unwrap_or_default();
    if !buffs.is_empty() {
        status.buffs = Some(StatusBuffs(Cow::Owned(buffs)));
    }
    ctx.send(player, &status);
    Ok(())
}

fn status(
    entity: EntityRef,
    (level, hero): (u8, u8),
    (hp, hp_max): (u32, u32),
    (mp, mp_max): (u32, u32),
) -> Status<'static> {
    Status {
        entity,
        level,
        hero_level: hero,
        hp_percent: MonsterSheet::percent(hp, hp_max),
        mp_percent: MonsterSheet::percent(mp, mp_max),
        hp,
        mp,
        hp_max,
        mp_max,
        unknown_10: 0,
        buffs: None,
    }
}
