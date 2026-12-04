//! Putting a player on a cell: on its own map at once (`tp`), or on another map through the engine's map change.
//! Portals and `player.teleport` share it (`docs/spec/world/portals.md` §3).

use content::CellPos;
use game_api::{Audience, Ctx, MoveError, PlayerKey, Request};
use ids::MapId;
use packets::entity::EntityRef;
use packets::movement::Teleported;

/// Moves `player` to `cell` of `map`. On the map it stands on, it stands there at once and the map sees it there
/// (`tp`); on another map, the engine changes its map after the handler returns ([`Request::ChangeMap`]: off its map,
/// the map join on the new one, a save).
///
/// # Errors
/// [`MoveError`] when the player is gone or stands on no map, or, on its own map, when the cell is not walkable (a
/// map change checks the cell itself: the caller checked it before).
pub fn put(ctx: &mut Ctx<'_>, player: PlayerKey, map: MapId, cell: CellPos) -> Result<(), MoveError> {
    let at = ctx
        .player(player)
        .ok_or(MoveError::NoPlayer)?
        .location()
        .ok_or(MoveError::NotPlaced)?;
    if at.map == map {
        on_map(ctx, player, cell)
    } else {
        ctx.request(Request::ChangeMap {
            player,
            map,
            cell: Some(cell),
        });
        Ok(())
    }
}

/// Moves `player` to `cell` of the map it stands on at once: it stands there (marked for saving), its last walk ends,
/// and the whole map, the player included, gets `tp` on the cell. An invisible game master's `tp` goes to itself
/// only, as its other moves do (`movement.md` §2.6).
///
/// Source: reference server, teleport on the map (it sets the position and broadcasts `tp` to the map). The map change
/// time does not change: the portal cooldown counts from the last map change only.
///
/// # Errors
/// [`MoveError`] when the player is gone, stands on no map, or the cell is not walkable.
pub fn on_map(ctx: &mut Ctx<'_>, player: PlayerKey, cell: CellPos) -> Result<(), MoveError> {
    ctx.move_player(player, cell)?;
    let Some(moved) = ctx.player_mut(player) else {
        return Err(MoveError::NoPlayer);
    };
    moved.last_walk = None;
    let (character, invisible) = (moved.character(), moved.flags.invisible);
    let Some(instance) = moved.instance() else {
        return Err(MoveError::NotPlaced);
    };
    let tp = Teleported {
        entity: EntityRef::player(character),
        x: cell.x,
        y: cell.y,
        unknown_4: 0,
    };
    let audience = if invisible {
        Audience::Player(player)
    } else {
        Audience::Map(instance)
    };
    ctx.broadcast(audience, &tp);
    Ok(())
}
