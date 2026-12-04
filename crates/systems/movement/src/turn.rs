//! Turning (`docs/spec/world/movement.md` §4).

use game_api::{Audience, Ctx, PacketError, PlayerKey};
use packets::entity::{EntityKind, EntityRef};
use packets::movement::{Turn, Turned};

/// The directions the client knows: `0..DIRECTIONS`.
///
/// Source: reference server, direction handler (a direction of 8 or more is refused).
pub const DIRECTIONS: u8 = 8;

/// `dir`: the player faces the direction, and the whole map, the player included, gets its `dir`.
///
/// Ignored (and counted as [`PacketError::NotNow`]): a direction of [`DIRECTIONS`] or more, a player entry that
/// names another player, an entry for a mate (no mates in this phase), a monster or an object. An invisible game
/// master does not turn at all.
///
/// Source: reference server, direction handler.
///
/// # Errors
/// [`PacketError::Malformed`] when the line is not a `dir`; [`PacketError::NotNow`] for the cases above, and when the
/// player stands on no map.
pub fn turn(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let request: Turn = game_api::decode(line)?;
    if request.direction >= DIRECTIONS {
        return Err(PacketError::NotNow);
    }
    let row = ctx.player(player).ok_or(PacketError::NotNow)?;
    let instance = row.instance().ok_or(PacketError::NotNow)?;
    if row.flags.invisible {
        return Ok(());
    }
    if request.entity.kind() != EntityKind::Player || request.entity.as_player() != Some(row.character()) {
        return Err(PacketError::NotNow);
    }
    let turned = Turned {
        entity: EntityRef::player(row.character()),
        direction: request.direction,
    };
    if let Some(row) = ctx.player_mut(player) {
        row.direction = request.direction;
    }
    ctx.broadcast(Audience::Map(instance), &turned);
    Ok(())
}
