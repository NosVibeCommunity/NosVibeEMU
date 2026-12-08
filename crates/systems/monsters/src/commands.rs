//! The command of the monsters system: `monster.spawn` (`$mob`; `docs/spec/toolkit/commands.md`,
//! `docs/spec/monsters/entities.md` §8).

use crate::Reads;
use crate::spawning::bring_unplaced;
use content::CellPos;
use core::fmt::Write as _;
use game_api::{
    Access, ChatForm, CommandCall, CommandError, CommandSpec, Ctx, Entity, Param, ParamKind, Player, PlayerKey, Reach,
    Role,
};
use ids::MonsterVnum;

const SPAWN_USAGE: &str = "monster.spawn <vnum> [<amount>] [<moves> yes|no] [<player>]";

/// The most monsters one `monster.spawn` puts on a map.
pub const MAX_AMOUNT: u16 = 50;

/// How far around the player the monsters are put, in cells on each axis.
pub const SPAWN_RADIUS: u16 = 3;

/// How many cells are drawn for each monster before it is put on the player's own cell.
const DRAWS: u32 = 16;

/// `monster.spawn <vnum> [<amount>] [<moves>] [<player>]`: puts `amount` monsters of `vnum` (default 1, at most
/// [`MAX_AMOUNT`]) on walkable cells drawn within [`SPAWN_RADIUS`] of the player (in game, the caller), shown with the
/// appearing effect. They stand for no placement: they never respawn and a reload of placements leaves them. `moves`
/// (default yes) says whether they wander (task 5.3).
///
/// Source: plan (`docs/plan/phase-5.md`, D101, "GM commands": spawns monsters around the caller; they do not respawn).
pub const SPAWN: CommandSpec = CommandSpec {
    name: "monster.spawn",
    aliases: &["mob"],
    summary: "Spawns monsters of a kind around a player; they never respawn.",
    params: const {
        &[
            Param::required("vnum", ParamKind::Integer, "the monster's definition"),
            Param::optional("amount", ParamKind::Integer, "how many (1 to 50; default 1)"),
            Param::optional(
                "moves",
                ParamKind::Choice(&["yes", "no"]),
                "whether they wander (default yes)",
            ),
            Param::optional("player", ParamKind::Player, "around whom (in game: yourself)"),
        ]
    },
    access: Access {
        role: Role::GameMaster,
        changes_state: true,
    },
    reach: Reach::Find,
    chat: ChatForm::Generic,
    handler: spawn,
};

fn spawn(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let usage = |_| CommandError::Usage(SPAWN_USAGE);
    let args = call.args();
    // The player first: every shard but its own answers `NotFound` before anything else (`Reach::Find`).
    let name = args.required("player").map_err(usage)?;
    let target = by_name(ctx, name).ok_or(CommandError::NotFound("player"))?;
    let vnum = MonsterVnum::new(args.required_number::<u32>("vnum").map_err(usage)?);
    let amount = args.number::<u16>("amount").map_err(usage)?.unwrap_or(1);
    if !(1..=MAX_AMOUNT).contains(&amount) {
        return Err(CommandError::Usage(SPAWN_USAGE));
    }
    let moves = args.get("moves") != Some("no");
    if ctx.view::<Reads>().monster(vnum).is_none() {
        return Err(CommandError::NotFound("monster"));
    }
    let at = ctx
        .player(target)
        .and_then(Player::location)
        .ok_or(CommandError::Refused("the player stands on no map"))?;
    let mut answer = String::from("{\"monsters\":[");
    let mut spawned = 0;
    for _ in 0..amount {
        let cell = draw_cell(ctx, at.map, at.cell);
        let Some(Entity::Monster(key)) = bring_unplaced(ctx, at.instance, vnum, cell, moves) else {
            continue;
        };
        let Some(monster) = ctx.monster(key) else {
            continue;
        };
        if spawned > 0 {
            answer.push(',');
        }
        let cell = monster.cell();
        let _ = write!(
            answer,
            "{{\"id\":{},\"x\":{},\"y\":{}}}",
            monster.client_id().get(),
            cell.x,
            cell.y
        );
        spawned += 1;
    }
    let _ = write!(answer, "],\"vnum\":{},\"map\":{}}}", vnum.get(), at.map.get());
    Ok(answer)
}

/// A walkable cell drawn within [`SPAWN_RADIUS`] of `around` on `map` ([`DRAWS`] tries), else `around` itself.
fn draw_cell(ctx: &mut Ctx<'_>, map: ids::MapId, around: CellPos) -> CellPos {
    let Some(grid) = ctx.view::<Reads>().grid(map) else {
        return around;
    };
    let span = u64::from(SPAWN_RADIUS) * 2 + 1;
    for _ in 0..DRAWS {
        let dx = ctx.rng().below(span);
        let dy = ctx.rng().below(span);
        let shift = |value: u16, delta: u64| {
            let delta = u16::try_from(delta).unwrap_or(0);
            (value + delta).checked_sub(SPAWN_RADIUS)
        };
        if let (Some(x), Some(y)) = (shift(around.x, dx), shift(around.y, dy)) {
            let cell = CellPos::new(x, y);
            if grid.is_walkable(cell) {
                return cell;
            }
        }
    }
    around
}

/// The player of the shard named `name`, without case.
fn by_name(ctx: &Ctx<'_>, name: &str) -> Option<PlayerKey> {
    ctx.world()
        .players()
        .find(|(_, player)| player.name.eq_ignore_ascii_case(name))
        .map(|(key, _)| key)
}
