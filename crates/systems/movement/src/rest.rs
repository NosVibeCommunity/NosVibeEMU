//! Sitting down and standing up (`docs/spec/world/movement.md` §3).

use game_api::{Audience, Ctx, Event, PacketError, PlayerKey};
use packets::entity::{EntityKind, EntityRef};
use packets::movement::{Rest, RestState};

/// `rest`: each player entry of the line sits the player down when it stands and stands it up when it sits, and the
/// whole map, the player included, gets its `rest`. Mate entries do nothing (no mates in this phase).
///
/// Source: reference server, sit handler (a toggle per player entry, whatever ID the entry names; mates by their
/// own rest event) and player rest event (the time of the rest is kept, the state toggled, and `rest` broadcast to
/// the map). An invisible game master's `rest` goes to itself only (`movement.md` §3).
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
    for entity in request.entities.iter() {
        if entity.kind() != EntityKind::Player {
            continue;
        }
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
