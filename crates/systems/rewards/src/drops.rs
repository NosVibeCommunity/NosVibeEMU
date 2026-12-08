//! A kill's rewards (`docs/spec/rewards/drops.md` §1–§2, `experience.md` §1): on a monster's `Died` killed by a
//! player, the experience to the killer and the owner, then gold and items rolled and laid on the ground for the
//! owner. And the game masters' ground commands (§5 there): `item.drop` (`$drop`) and `ground.clear`
//! (`$cleardrops`).

use crate::experience::{self, Experience, ExperienceSplit};
use crate::{Reads, ground};
use content::{CellPos, Drop, ItemAttributes, Lang, Progression};
use game_api::{
    Access, ChatForm, CommandCall, CommandError, CommandSpec, Ctx, Entity, Event, MapInstanceId, NewGroundItem, Param,
    ParamKind, PlayerKey, Reach, Role, search,
};
use ids::{ItemVnum, MapId, MonsterVnum, TextKey, TextTable};

/// The monster's numbers the rewards read, copied out of its definition.
#[derive(Clone, Copy, Debug)]
struct Victim {
    vnum: MonsterVnum,
    level: u8,
    race: u8,
    xp: i32,
    job_xp: i32,
    instance: MapInstanceId,
    map: MapId,
    cell: CellPos,
}

/// On `Died` of a monster with a player or a player's companion as its killer (the companion's owner then: D120):
/// experience (killer, then owner, each with its companions' part), a partner's agility, gold, then items, in the
/// reference server's order. A monster killed by nobody, or whose definition the version no longer has, gives
/// nothing.
///
/// Source: reference server, the kill bonus (experience, gold, drops, in this order; only for a player's kill).
pub fn on_died(ctx: &mut Ctx<'_>, event: &Event) {
    let Event::Died {
        entity: Entity::Monster(monster),
        killer: Some(killer),
        first_damager,
    } = *event
    else {
        return;
    };
    // A companion's kill is its owner's (D120).
    let killer = match killer {
        Entity::Player(player) => player,
        Entity::Mate(mate) => match ctx.mate(mate) {
            Some(m) => m.owner(),
            None => return,
        },
        _ => return,
    };
    let view = ctx.view::<Reads>();
    let Some(m) = ctx.monster(monster) else {
        return;
    };
    let (vnum, cell) = (m.vnum, m.cell());
    let instance = monster.instance();
    let (Some(def), Some(map)) = (view.monster(vnum), ctx.world().instance(instance).map(|i| i.map())) else {
        return;
    };
    let (xp, job_xp) = experience::monster_experience(def.level, def.xp, def.job_xp);
    let victim = Victim {
        vnum,
        level: def.level,
        race: def.race.race,
        xp,
        job_xp,
        instance,
        map,
        cell,
    };
    let owner = owner(ctx, instance, killer, first_damager);
    reward_experience(ctx, &victim, killer, owner);
    crate::companions::agility(ctx, killer, victim.level);
    drop_gold(ctx, &victim, owner);
    drop_items(ctx, &victim, killer, owner);
}

/// The owner of a kill's rewards: its first damager when that is a player standing on the instance, else the killer.
///
/// Source: reference server, the kill bonus (the drop owner is the first of the damagers, if online on the same map
/// instance, else the killer). The seam of Phase 8's groups (D104): each drop's owner by the owner's group's share
/// mode is [`crate::shared::drop_owner`]'s, the experience split [`crate::shared::members_here`]'s.
#[must_use]
pub fn owner(ctx: &Ctx<'_>, instance: MapInstanceId, killer: PlayerKey, first_damager: Option<Entity>) -> PlayerKey {
    match first_damager {
        Some(Entity::Player(first)) if ctx.player(first).is_some_and(|p| p.instance() == Some(instance)) => first,
        _ => killer,
    }
}

/// The killer's experience (divided when it is not the owner, with a chat line), then the owner's (divided) when the
/// owner is someone else, each followed by its companions' shares (never divided). A dead killer gets none.
///
/// Source: reference server, the experience generation (the killer's, then "give experience to the monster's owner",
/// both decreased when they differ; the mates' experience is sent before the decrease).
fn reward_experience(ctx: &mut Ctx<'_>, victim: &Victim, killer: PlayerKey, owner: PlayerKey) {
    if let Some(members) = crate::shared::members_here(ctx, killer, victim.instance) {
        reward_group(ctx, victim, killer, owner, &members);
        return;
    }
    let progression = ctx.view::<Reads>().progression();
    let shared = killer != owner;
    let alive = ctx.player(killer).is_some_and(|p| !p.fight.is_dead());
    if alive {
        let gained = of(ctx, progression, killer, victim, shared);
        experience::give(ctx, killer, gained);
        crate::companions::give(ctx, progression, killer, victim.level, victim.xp);
        if shared {
            experience::tell_not_first(ctx, killer);
        }
    }
    if shared {
        let gained = of(ctx, progression, owner, victim, true);
        experience::give(ctx, owner, gained);
        crate::companions::give(ctx, progression, owner, victim.level, victim.xp);
    }
}

/// A kill of a member of a group with others on the instance (`members`, join order; D161, `experience.md` §6): each
/// living member gets its split of the kill ([`experience::kill_experience_split`]: its row for the members there,
/// its level over the sum of theirs), divided when the kill's owner is outside the group, then its companions' part
/// of its split; the killer is told when divided, and the outside owner gets its own divided part as alone.
///
/// Source: reference server, the experience generation (every living member on the killer's instance; the decrease
/// unless the monster's owner is a member; the owner outside the group given its own decreased part).
fn reward_group(ctx: &mut Ctx<'_>, victim: &Victim, killer: PlayerKey, owner: PlayerKey, members: &[PlayerKey]) {
    let progression = ctx.view::<Reads>().progression();
    let count = u8::try_from(members.len()).unwrap_or(u8::MAX);
    // No row for this many (the table is checked to start at 2; a larger group has none): each living member gets the
    // kill unscaled, as alone, under the same rules otherwise (review R1-9: the dead get nothing, the owner's
    // teammates are not outsiders).
    let row = progression.group_share(count);
    let levels: Vec<u8> = members
        .iter()
        .map(|&m| ctx.player(m).map_or(0, |p| p.levels.level))
        .collect();
    let sum_levels: u32 = levels.iter().map(|&level| u32::from(level)).sum();
    // The owner stands on the instance (or is the killer): outside the group exactly when it is not among them.
    let outside = !members.contains(&owner);
    for (&member, &level) in members.iter().zip(&levels) {
        if ctx.player(member).is_none_or(|p| p.fight.is_dead()) {
            continue;
        }
        let split = row.map(|row| ExperienceSplit {
            level_share: row.level,
            job_share: row.job,
            denominator: progression.groups().denominator,
            member_level: level,
            members: count,
            sum_levels,
        });
        let gained = of_split(ctx, progression, member, victim, outside, true, split);
        experience::give(ctx, member, gained);
        let victim_xp = u64::try_from(victim.xp).unwrap_or(0);
        let mate_xp = split.map_or(victim_xp, |split| split.apply(victim_xp, false));
        crate::companions::give(
            ctx,
            progression,
            member,
            victim.level,
            i32::try_from(mate_xp).unwrap_or(i32::MAX),
        );
    }
    if outside {
        experience::tell_not_first(ctx, killer);
        let gained = of(ctx, progression, owner, victim, true);
        experience::give(ctx, owner, gained);
        crate::companions::give(ctx, progression, owner, victim.level, victim.xp);
    }
}

fn of(ctx: &Ctx<'_>, progression: &Progression, player: PlayerKey, victim: &Victim, shared: bool) -> Experience {
    of_split(ctx, progression, player, victim, shared, false, None)
}

fn of_split(
    ctx: &Ctx<'_>,
    progression: &Progression,
    player: PlayerKey,
    victim: &Victim,
    shared: bool,
    grouped: bool,
    split: Option<ExperienceSplit>,
) -> Experience {
    let view = ctx.view::<Reads>();
    ctx.player(player).map_or_else(Experience::default, |p| {
        experience::kill_experience_split(
            progression,
            view.specialists(),
            p.levels.level,
            p.levels.hero,
            experience::card_level(view, p),
            victim.level,
            crate::companions::team_xp(view.companions(), p, victim.xp),
            victim.job_xp,
            shared,
            grouped,
            split,
        )
    })
}

/// Whether a player of `level` is penalised on a monster of `monster_level`: more than the gap above a monster below
/// the level (`[drops]`).
///
/// Source: reference server, the kill bonus's level penalty (more than 10 levels above a monster below level 70).
#[must_use]
pub fn penalised(progression: &Progression, level: u8, monster_level: u8) -> bool {
    let rules = progression.drops();
    monster_level < rules.penalty_below_monster_level
        && i32::from(level) - i32::from(monster_level) > i32::from(rules.penalty_level_gap)
}

/// The gold of a kill, for the owner: none from the races of `no_gold_races` nor for a penalised owner; off a base
/// map none when `base_maps_only`; else `rand(min × level, max × level)` × the gold rate, with `chance_percent`; laid
/// on the monster's cell as the gold item.
///
/// Source: reference server, the kill bonus's gold (its draw of the amount, then of the chance).
fn drop_gold(ctx: &mut Ctx<'_>, victim: &Victim, owner: PlayerKey) {
    let view = ctx.view::<Reads>();
    let progression = view.progression();
    let gold = progression.gold();
    let base = view.map(victim.map).is_some_and(|map| map.flags().is_base());
    let Some((owner_level, character)) = ctx.player(owner).map(|p| (p.levels.level, p.character())) else {
        return;
    };
    if gold.no_gold_races.contains(&victim.race) || penalised(progression, owner_level, victim.level) {
        return;
    }
    let level = u64::from(victim.level);
    let amount = if gold.base_maps_only && !base {
        0
    } else {
        let low = u64::from(gold.min_per_level) * level;
        let high = u64::from(gold.max_per_level) * level;
        ctx.rng().between(low, high) * u64::from(progression.rates().gold)
    };
    if ctx.rng().below(100) >= u64::from(gold.chance_percent) || amount == 0 {
        return;
    }
    let amount = u32::try_from(amount).unwrap_or(u32::MAX);
    let item = ItemVnum::new(gold.item);
    let holder = crate::shared::drop_owner(ctx, victim.instance, owner, item, amount);
    let character = ctx.player(holder).map_or(character, game_api::Player::character);
    ground::drop(
        ctx,
        victim.instance,
        NewGroundItem {
            vnum: item,
            amount,
            cell: victim.cell,
            owner: Some(character),
            dropped_by: Some(victim.vnum),
        },
    );
}

/// The items of a kill, for the owner: each drop of the monster's list, then (but for the races of `no_gold_races`)
/// each of its map's, rolled on its own: `chance × rate` in its file's unit, × the penalty percent when the killer is
/// penalised. Each lands on a walkable cell next to the monster, else its own.
///
/// Source: reference server, the kill bonus's drops (each drop rolled on its own, the penalty ×0.1, the map's drops
/// not for the races "fixed" and "other", the cell drawn within one of the monster's).
fn drop_items(ctx: &mut Ctx<'_>, victim: &Victim, killer: PlayerKey, owner: PlayerKey) {
    let view = ctx.view::<Reads>();
    let progression = view.progression();
    let (Some(killer_level), Some(character)) = (
        ctx.player(killer).map(|p| p.levels.level),
        ctx.player(owner).map(game_api::Player::character),
    ) else {
        return;
    };
    let percent = if penalised(progression, killer_level, victim.level) {
        u64::from(progression.drops().penalty_percent)
    } else {
        100
    };
    let rate = u64::from(progression.rates().drop);
    let own = view.drops(victim.vnum).map(|list| &*list.drops).unwrap_or_default();
    let map = (!progression.gold().no_gold_races.contains(&victim.race))
        .then(|| view.map_drops(victim.map).map(|def| &def.drop))
        .into_iter()
        .flatten();
    let grid = view.grid(victim.map);
    for drop in own.iter().chain(map) {
        if !rolled(ctx, drop, rate, percent) {
            continue;
        }
        let cell = near(ctx, victim.cell, |cell| grid.is_some_and(|g| g.is_walkable(cell)));
        let holder = crate::shared::drop_owner(ctx, victim.instance, owner, drop.item, drop.amount);
        let character = ctx.player(holder).map_or(character, game_api::Player::character);
        ground::drop(
            ctx,
            victim.instance,
            NewGroundItem {
                vnum: drop.item,
                amount: drop.amount,
                cell,
                owner: Some(character),
                dropped_by: Some(victim.vnum),
            },
        );
    }
}

/// Whether `drop` falls: a draw below its chance (× `rate`, × `percent` / 100) out of its unit.
fn rolled(ctx: &mut Ctx<'_>, drop: &Drop, rate: u64, percent: u64) -> bool {
    let chance = u64::from(drop.chance) * rate * percent / 100;
    ctx.rng().below(u64::from(drop.chance_in)) < chance
}

/// A cell next to `cell` (each axis −1, 0 or +1), or `cell` itself when the drawn one is not `walkable`.
fn near(ctx: &mut Ctx<'_>, cell: CellPos, walkable: impl Fn(CellPos) -> bool) -> CellPos {
    let dx = ctx.rng().below(3);
    let dy = ctx.rng().below(3);
    let x = (u32::from(cell.x) + u32::try_from(dx).unwrap_or(1)).checked_sub(1);
    let y = (u32::from(cell.y) + u32::try_from(dy).unwrap_or(1)).checked_sub(1);
    match (
        x.and_then(|x| u16::try_from(x).ok()),
        y.and_then(|y| u16::try_from(y).ok()),
    ) {
        (Some(x), Some(y)) if walkable(CellPos::new(x, y)) => CellPos::new(x, y),
        _ => cell,
    }
}

const GM: Access = Access {
    role: Role::GameMaster,
    changes_state: true,
};

const DROP_USAGE: &str = "item.drop <vnum> [amount] [<player>]";

/// `item.drop <vnum> [amount] [<player>]`: lays an item on the ground at the player's feet, for anyone to pick up
/// (no owner, no monster): `drop` to the instance, as a kill's drop (§3); `amount` default 1, at most the item's stack
/// (1 for wearables; the configured gold number any amount, with or without an item definition). Picking it up makes the item (`created`, the inventory's pickup).
///
/// Source: reference server, its `drop <vnum> <amount>` (a game administrator's: the drop event at the caller's
/// cell; it checks nothing). The target, the default amount and the stack check are ours; its role a game master's
/// (D174: `docs/plan/commands.md`).
pub const DROP: CommandSpec = CommandSpec {
    name: "item.drop",
    aliases: &["drop"],
    summary: "Drops an item on the ground at a player's feet, for anyone to pick up.",
    params: const {
        &[
            Param::required("vnum", ParamKind::Integer, "the item's number"),
            Param::optional("amount", ParamKind::Integer, "how many (default 1, at most its stack)"),
            Param::optional("player", ParamKind::Player, "at whose feet (in game: yours)"),
        ]
    },
    access: GM,
    reach: Reach::Find,
    chat: ChatForm::Template("Dropped {amount} × {name} ({vnum}) at {player}'s feet."),
    handler: drop_command,
};

fn drop_command(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let usage = |_| CommandError::Usage(DROP_USAGE);
    let args = call.args();
    let player = target_player(ctx, args.required("player").map_err(usage)?)?;
    let vnum = ItemVnum::new(args.required_number::<u32>("vnum").map_err(usage)?);
    let amount = args.number::<u32>("amount").map_err(usage)?.unwrap_or(1);
    let view = ctx.view::<Reads>();
    // The configured gold number first: monster gold and pickups use it without an item definition, so it needs
    // none here either. Its name is the item text when the content has one, else `gold`.
    let item_name = |attributes: &ItemAttributes| view.text(Lang::Uk, TextKey::new(TextTable::Item, attributes.name));
    let (most, name) = if vnum.get() == view.progression().gold().item {
        let name = view.item_attributes(vnum).and_then(item_name).unwrap_or("gold");
        (u32::MAX, name)
    } else {
        let (stats, attributes) = view
            .item(vnum)
            .zip(view.item_attributes(vnum))
            .ok_or(CommandError::Refused("no item has that number"))?;
        let most = if stats.kind.is_wearable() {
            1
        } else {
            u32::from(attributes.stack.max(1))
        };
        (most, item_name(attributes).unwrap_or(""))
    };
    if amount == 0 || amount > most {
        return Err(CommandError::Refused(
            "the amount is 0 or above the item's stack (1 for wearables)",
        ));
    }
    let at = ctx
        .player(player)
        .and_then(game_api::Player::location)
        .ok_or(CommandError::Refused("the player stands on no map"))?;
    ground::drop(
        ctx,
        at.instance,
        NewGroundItem {
            vnum,
            amount,
            cell: at.cell,
            owner: None,
            dropped_by: None,
        },
    );
    let mut answer = format!(
        "{{\"player\":\"{}\",\"vnum\":{},\"amount\":{amount},\"x\":{},\"y\":{},\"name\":",
        name_of(ctx, player),
        vnum.get(),
        at.cell.x,
        at.cell.y
    );
    search::quote(&mut answer, name);
    answer.push('}');
    Ok(answer)
}

const CLEAR_USAGE: &str = "ground.clear [radius] [<player>]";

/// The widest `ground.clear` radius, in cells.
pub const MAX_CLEAR_RADIUS: u16 = 30;

/// `ground.clear [radius] [<player>]`: takes every item off the ground of the player's map instance, or those within
/// `radius` cells of it on each axis (1 to [`MAX_CLEAR_RADIUS`]), each with its `out 9` to the instance; nobody gets them.
///
/// Source: reference server, its `cleardrops [range]` (range 0, the default: the whole map; else those in range;
/// `out` for each).
pub const CLEAR: CommandSpec = CommandSpec {
    name: "ground.clear",
    aliases: &["cleardrops"],
    summary: "Takes the items off the ground of a player's map, or within a radius of it.",
    params: const {
        &[
            Param::optional(
                "radius",
                ParamKind::Integer,
                "how far, 1 to 30 (default: the whole map)",
            ),
            Param::optional("player", ParamKind::Player, "around whom (in game: yourself)"),
        ]
    },
    access: GM,
    reach: Reach::Find,
    chat: ChatForm::Template("Removed {removed} items from the ground around {player}."),
    handler: clear_ground,
};

fn clear_ground(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let usage = |_| CommandError::Usage(CLEAR_USAGE);
    let args = call.args();
    let player = target_player(ctx, args.required("player").map_err(usage)?)?;
    let radius = args.number::<u16>("radius").map_err(usage)?;
    if radius.is_some_and(|radius| !(1..=MAX_CLEAR_RADIUS).contains(&radius)) {
        return Err(CommandError::Usage(CLEAR_USAGE));
    }
    let at = ctx
        .player(player)
        .and_then(game_api::Player::location)
        .ok_or(CommandError::Refused("the player stands on no map"))?;
    let keys: Vec<game_api::GroundKey> = ctx
        .world()
        .ground_items(at.instance)
        .filter(|(_, item)| radius.is_none_or(|radius| within(at.cell, item.cell(), radius)))
        .map(|(key, _)| key)
        .collect();
    let mut removed = 0_u32;
    for key in keys {
        if ground::remove(ctx, key).is_some() {
            removed += 1;
        }
    }
    Ok(format!(
        "{{\"player\":\"{}\",\"removed\":{removed}}}",
        name_of(ctx, player)
    ))
}

/// The player of the shard named `name`, without case.
fn target_player(ctx: &Ctx<'_>, name: &str) -> Result<PlayerKey, CommandError> {
    ctx.world()
        .players()
        .find(|(_, player)| player.name.eq_ignore_ascii_case(name))
        .map(|(key, _)| key)
        .ok_or(CommandError::NotFound("player"))
}

/// The player's name, for an answer (names need no JSON escaping).
fn name_of<'c>(ctx: &'c Ctx<'_>, player: PlayerKey) -> &'c str {
    ctx.player(player).map_or("", |p| &*p.name)
}

/// Whether `cell` is within `radius` cells of `at` on each axis.
fn within(at: CellPos, cell: CellPos, radius: u16) -> bool {
    at.x.abs_diff(cell.x) <= radius && at.y.abs_diff(cell.y) <= radius
}
