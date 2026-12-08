//! The walk check (`docs/spec/world/movement.md` §2).
//!
//! Source of every rule: reference server, walk handler, unless a rule names another.

use content::CellPos;
use content::effects::StateFlag;
use game_api::path::Reach;
use game_api::{Audience, Ctx, GameTime, Location, PacketError, Player, PlayerKey, Walk};
use packets::entity::EntityRef;
use packets::movement::{Condition, Moved, Teleported, Walk as WalkRequest};
use rules::position::{WalkBudget, WalkTolerance, expected_cell, walk_duration_ms, walk_path_limit};
use rules::stats::StateSet;

/// How long after sitting down or standing up the server measures a walk from where it expects the client along the
/// last accepted walk; at any other time it measures from the last accepted target (the player's cell).
///
/// Source: reference server, walk handler (the expected position is used only while its last sitting time plus one
/// second is not past; `movement.md` §2.3, accepted by the owner on 2026-12-04).
pub const REST_WINDOW_MS: u64 = 1000;

/// `walk`: checks the target cell, the distance, the movement budget and the way, then moves the player or puts it
/// back.
///
/// In order: a speed that is not the player's is answered with `cond` (and the walk goes on); a target cell that is
/// not walkable, that lies beyond the tolerance from where the server expects the client, that the player's movement
/// budget cannot pay for (`movement.md` §2.7) or that no way short enough reaches (§2.8: through a wall) is refused
/// with `cond` to the walker and `tp` on its cell to the map; otherwise the player moves there (marked for saving), the rest of
/// the map gets `mv` (unless the walker is invisible), and the walker gets `cond`.
///
/// # Errors
/// [`PacketError::Malformed`] when the line is not a `walk`; [`PacketError::NotNow`] when the player stands on no
/// map or is dead (reference server: a dead character does not walk; `docs/spec/combat/death.md` §2).
pub fn walk(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let request: WalkRequest = game_api::decode(line)?;
    let now = ctx.now();
    let walker = ctx
        .player(player)
        .filter(|p| !p.fight.is_dead())
        .ok_or(PacketError::NotNow)?;
    let at = walker.location().ok_or(PacketError::NotNow)?;
    let (character, speed, invisible) = (walker.character(), walker.speed, walker.flags.invisible);
    let trading = walker.trade().is_some();
    let states = walker.stats.sheet.states();
    let expected = expected_start(walker, at.cell, now);
    let owed_until = owed_until(walker, at.cell, now);
    // The check value of the line is not read (`movement.md` §2.1): the reference server ignores it.

    let me = EntityRef::player(character);
    if request.speed != speed {
        ctx.send(player, &condition(me, speed, states));
    }

    let target = CellPos::new(request.x, request.y);
    let view = ctx.view::<crate::Reads>();
    let walkable = view.grid(at.map).is_some_and(|grid| grid.is_walkable(target));
    let rules = view.world().walk();
    // A buff's "cannot move" state holds the player where it is (reference server: refused, the client put back;
    // `movement.md` §2.4), and so does a trade (D166, `docs/spec/trade/exchange.md` §6: reference server, the walk
    // handler refuses while the player is in an exchange). Shops and the other holds come with their systems (open
    // question 2).
    let held = trading || states.contains(StateFlag::CannotMove);
    let tolerance = WalkTolerance::new(rules, speed, false);
    let budget = WalkBudget::new(tolerance, speed, rules.cell_ms_at_speed_1);
    let limit = walk_path_limit(tolerance);
    // The cell the walk is measured from: where the client is expected (after a rest, along the last walk), else the
    // player's cell. The straight line along a walk that went round an obstacle can cross a wall or leave the grid:
    // from a cell that is not walkable, or with no way from it, the walk is measured from the player's cell instead
    // (council R1-9), so an honest walk is never refused for where the server guessed the client was.
    let mut starts = [Some(expected), None];
    if expected != at.cell {
        starts[1] = Some(at.cell);
    }
    let mut accepted = None;
    for from in starts.into_iter().flatten() {
        if held || !walkable {
            break;
        }
        if !view.grid(at.map).is_some_and(|grid| grid.is_walkable(from)) {
            continue;
        }
        let duration = walk_duration_ms(from, target, speed, rules.cell_ms_at_speed_1);
        // The movement budget (`movement.md` §2.7): the walks since the budget started may run at most its allowance
        // ahead of the clock, so short walks in a row cover no more than the speed allows.
        // Too far or too fast from where the client is expected: refused, not measured again from elsewhere.
        let Some(owed) = budget.charge(now.as_millis(), owed_until.as_millis(), duration) else {
            break;
        };
        if !tolerance.allows(from, target) {
            break;
        }
        // Last, as the dearest: a way from `from` to the target, at most 1.5 × the tolerance long (√2, rounded up),
        // so a walk does not cross a wall (`movement.md` §2.8).
        if matches!(
            ctx.walkable_within::<crate::Reads>(at.map, from, target, limit),
            Reach::Unreachable
        ) {
            continue;
        }
        accepted = Some((from, duration, owed));
        break;
    }
    let Some((from, duration, owed_until)) = accepted else {
        refuse(ctx, player, me, at, speed, invisible, states);
        return Ok(());
    };

    ctx.move_player(player, target).map_err(|_| PacketError::NotNow)?;
    if let Some(row) = ctx.player_mut(player) {
        row.last_walk = Some(Walk {
            from,
            to: target,
            at: now,
            until: now.plus_millis(duration),
        });
        // At most the allowance ahead of now: a few seconds.
        row.walk_owed_ms = u32::try_from(owed_until.saturating_sub(now.as_millis())).unwrap_or(u32::MAX);
    }
    if !invisible {
        let moved = Moved {
            entity: me,
            x: target.x,
            y: target.y,
            speed,
        };
        ctx.broadcast(Audience::MapExcept(at.instance, player), &moved);
    }
    ctx.send(player, &condition(me, speed, states));
    Ok(())
}

/// Where the server expects the client when a walk arrives, the cell the distance is measured from: along the last
/// accepted walk at `now` when the player sat down or stood up at most [`REST_WINDOW_MS`] ago, that walk is not over
/// and the player still stands on its target (nothing moved it since); else the player's cell.
#[must_use]
pub fn expected_start(player: &Player, cell: CellPos, now: GameTime) -> CellPos {
    let rested_lately = player
        .rested_at()
        .is_some_and(|rested| now.millis_since(rested) <= REST_WINDOW_MS);
    match player.last_walk {
        Some(walk) if rested_lately && now <= walk.until && walk.to == cell => expected_cell(
            walk.from,
            walk.to,
            now.millis_since(walk.at),
            walk.until.millis_since(walk.at),
        ),
        _ => cell,
    }
}

/// Until when the player owes walking time when a walk arrives at `now` (`movement.md` §2.7): what its last accepted
/// walk left when the player still stands on that walk's target, else nothing (`now`): a budget starts again when
/// nothing was walked on this map yet, and when something moved the player since (a push or a pull: the engine and
/// the systems that move a player otherwise forget its last walk).
#[must_use]
pub fn owed_until(player: &Player, cell: CellPos, now: GameTime) -> GameTime {
    match player.last_walk {
        Some(walk) if walk.to == cell => walk.at.plus_millis(u64::from(player.walk_owed_ms)),
        _ => now,
    }
}

/// The answer to a refused walk: `cond` to the walker, then `tp` on the cell it stands on to the whole map, the
/// walker included (reference server: walk handler, its refusal; the `tp` is a map broadcast). An invisible game
/// master's `tp` goes to itself only (`movement.md` §2.6: nobody else may learn it is there).
fn refuse(
    ctx: &mut Ctx<'_>,
    player: PlayerKey,
    me: EntityRef,
    at: Location,
    speed: u8,
    invisible: bool,
    states: StateSet,
) {
    ctx.send(player, &condition(me, speed, states));
    let back = Teleported {
        entity: me,
        x: at.cell.x,
        y: at.cell.y,
        unknown_4: 0,
    };
    let audience = if invisible {
        Audience::Player(player)
    } else {
        Audience::Map(at.instance)
    };
    ctx.broadcast(audience, &back);
}

/// A player's `cond`: whether its states keep it from attacking or moving, and its speed.
///
/// Source: reference server, `cond` generation.
#[must_use]
pub const fn condition(entity: EntityRef, speed: u8, states: StateSet) -> Condition {
    Condition {
        entity,
        cannot_attack: states.contains(StateFlag::CannotAttack),
        cannot_move: states.contains(StateFlag::CannotMove),
        speed,
    }
}
