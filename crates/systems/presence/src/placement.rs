//! Where a character entering the world stands (`docs/spec/world/entry.md` §1).

use content::{CellPos, Content, Place};
use game_api::{Arrival, Ctx, PlayerKey, Rng, random_open_cell};

/// The placement the engine asks for on every entry: a character the world never saved starts around the start
/// point ([`start_place`]); any other stands where it was saved, or on a random position of that map when the saved
/// cell is not walkable ([`saved_place`]).
pub fn place(ctx: &mut Ctx<'_>, _player: PlayerKey, arrival: Arrival) -> Place {
    let content = ctx.content();
    if arrival.never_saved {
        start_place(content, ctx.rng())
    } else {
        saved_place(content, ctx.rng(), arrival)
    }
}

/// A new character's place: the start point moved by a random offset in `[-radius, radius]` on each axis, or the
/// start point itself when that cell is not walkable (blocked, or outside the grid).
///
/// Source: reference server, character creation (the start point plus a random offset on each axis, the start
/// point when the cell is blocked). Its offset is drawn in `[-radius, radius - 1]` (an exclusive upper bound); ours
/// is symmetric (`docs/spec/world/maps.md` §5).
pub fn start_place(content: &Content, rng: &mut Rng) -> Place {
    let start = content.world().start();
    let dx = offset(rng, start.radius);
    let dy = offset(rng, start.radius);
    let moved = shift(start.cell.x, dx)
        .zip(shift(start.cell.y, dy))
        .map(|(x, y)| CellPos::new(x, y));
    let walkable = |cell: &CellPos| content.map(start.map).is_some_and(|map| map.grid().is_walkable(*cell));
    Place {
        map: start.map,
        cell: moved.filter(walkable).unwrap_or(start.cell),
    }
}

/// A saved character's place: its saved cell when walkable; a random position of its map when the cell is blocked or
/// outside the grid (a cell whose 3×3 neighbourhood is walkable, any walkable cell when none has that room:
/// [`random_open_cell`]); the safe place when the map no longer exists or has no walkable cell.
///
/// Source: reference server, character load (a blocked saved cell becomes a random position of the map, drawn among
/// the cells with walkable neighbours).
pub fn saved_place(content: &Content, rng: &mut Rng, arrival: Arrival) -> Place {
    let Some(map) = content.map(arrival.map) else {
        return content.world().safe();
    };
    if map.grid().is_walkable(arrival.cell) {
        return Place {
            map: arrival.map,
            cell: arrival.cell,
        };
    }
    random_open_cell(map.grid(), rng)
        .map_or_else(|| content.world().safe(), |cell| Place { map: arrival.map, cell })
}

/// A random offset in `[-radius, radius]`, every value equally likely.
fn offset(rng: &mut Rng, radius: u8) -> i32 {
    let span = 2 * u64::from(radius);
    i32::try_from(rng.between(0, span)).map_or(0, |drawn| drawn - i32::from(radius))
}

/// `coordinate + delta`, when it is still a coordinate.
fn shift(coordinate: u16, delta: i32) -> Option<u16> {
    u16::try_from(i32::from(coordinate) + delta).ok()
}
