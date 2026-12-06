//! Sitting down and standing up (`docs/spec/world/movement.md` §3).

use game_api::{Audience, ClientId, Ctx, Entity, Event, MapInstanceId, MateKey, PacketError, PlayerKey};
use packets::entity::{EntityKind, EntityRef};
use packets::movement::{Rest, RestState};

/// `rest`: each player entry of the line sits the player down when it stands and stands it up when it sits, and the
/// whole map, the player included, gets its `rest`. Each mate entry naming one of the player's own mates on its map
/// sits it down or stands it up: as the player when a player entry came before it on the line, else a toggle; the
/// map gets its `rest 2`. Other entries do nothing.
///
/// Source: reference server, sit handler (a toggle per player entry, whatever ID the entry names; a mate entry after
/// a player entry follows the player's new state, else toggles) and the player and mate rest events (the time of the
/// rest is kept, the state set, and `rest` broadcast to the map). An invisible game master's `rest` goes to itself
/// only (`movement.md` §3).
///
/// # Errors
/// [`PacketError::Malformed`] when the line is not a `rest`; [`PacketError::NotNow`] when the player stands on no
/// map or is dead (`docs/spec/combat/death.md` §2).
pub fn rest(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let request: Rest = game_api::decode(line)?;
    let now = ctx.now();
    let instance = ctx
        .player(player)
        .filter(|p| !p.fight.is_dead())
        .and_then(game_api::Player::instance)
        .ok_or(PacketError::NotNow)?;
    let mut with_player = false;
    for entity in request.entities.iter() {
        if entity.kind() == EntityKind::Npc {
            rest_mate(ctx, player, instance, entity, with_player);
            continue;
        }
        if entity.kind() != EntityKind::Player {
            continue;
        }
        with_player = true;
        let Some(row) = ctx.player_mut(player) else {
            return Err(PacketError::NotNow);
        };
        row.flags.sitting = !row.flags.sitting;
        row.set_rested_at(Some(now));
        let state = RestState {
            entity: EntityRef::player(row.character()),
            sitting: row.flags.sitting,
        };
        let audience = if row.flags.invisible {
            Audience::Player(player)
        } else {
            Audience::Map(instance)
        };
        ctx.broadcast(audience, &state);
    }
    Ok(())
}

/// A mate entry of `rest`: the player's own mate on its map sits as the player does (`with_player`) or toggles.
fn rest_mate(ctx: &mut Ctx<'_>, player: PlayerKey, instance: MapInstanceId, entity: EntityRef, with_player: bool) {
    let Some(mate) = entity.client_id().and_then(|id| own_mate(ctx, player, instance, id)) else {
        return;
    };
    let Some(row) = ctx.player(player) else {
        return;
    };
    let (owner_sitting, invisible) = (row.flags.sitting, row.flags.invisible);
    let Some(m) = ctx.mate_mut(mate) else {
        return;
    };
    m.sitting = if with_player { owner_sitting } else { !m.sitting };
    let state = RestState {
        entity: EntityRef::npc(m.client_id().get()),
        sitting: m.sitting,
    };
    let audience = if invisible {
        Audience::Player(player)
    } else {
        Audience::Map(instance)
    };
    ctx.broadcast(audience, &state);
}

/// The player's own mate on `instance` the client knows by `id`.
pub fn own_mate(ctx: &Ctx<'_>, player: PlayerKey, instance: MapInstanceId, id: u32) -> Option<MateKey> {
    let entity = ctx
        .world()
        .entity_by_client_id(instance, game_api::EntityKind::Mate, ClientId::new(id))?;
    let Entity::Mate(mate) = entity else {
        return None;
    };
    (ctx.mate(mate)?.owner() == player).then_some(mate)
}

/// On [`Event::LeftMap`]: the player stands up, so it arrives standing on its next map.
///
/// Source: reference server, leave map event (it clears the sitting state).
pub fn stand_up_on_leaving(ctx: &mut Ctx<'_>, event: &Event) {
    let Event::LeftMap { player, .. } = *event else {
        return;
    };
    if let Some(row) = ctx.player_mut(player) {
        row.flags.sitting = false;
    }
}
