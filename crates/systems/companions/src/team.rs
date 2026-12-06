//! The team on the map (`docs/spec/companions/entities.md` §3): its members stand next to their owner after each map
//! join and leave with it; one left far behind is placed next to it again; `n_run 4` sends one back to the kennel or
//! summons one into the team.

use crate::{Reads, look};
use content::{CellPos, Grid};
use game_api::{
    Audience, CompanionKind, CompanionRef, Ctx, Event, Location, MapInstanceId, MateKey, NewMate, PacketError, Player,
    PlayerKey, TeamDelay,
};
use packets::chat::{ChatColor, ChatText, MessageKind, ScreenMessage, Speech};
use packets::companions::{Control, DialogRun, mate_action};
use packets::entity::EntityRef;
use packets::movement::{Condition, Teleported};
use packets::specialists::Delay;
use packets::ui::{DialogAnswer, Question};
use packets::world::EntityOut;
use std::borrow::Cow;

/// How long the bars of `n_run 4` last (the send back and the summon), in milliseconds.
///
/// Source: reference server, its delayed actions' default time (3 s) for kicking and summoning a pet.
pub const BAR_MS: u64 = 3000;

/// The `guri` kind of the send back bar.
///
/// Source: reference server, guri type "send back" (10).
pub const SEND_BACK_BAR: u8 = 10;

/// The `guri` kind of the summon bar.
///
/// Source: reference server, guri type "summon" (11).
pub const SUMMON_BAR: u8 = 11;

/// The question of `n_run 4 4` (`PET_DIALOG_ASK_SEND_BACK`).
pub const ASK_SEND_BACK: &str = "Do you want to send your NosMate back to the Miniland?";

/// A pet sent back (`PET_MESSAGE_KICKED`), in the chat in red and in the middle of the screen.
pub const PET_SENT_BACK: &str = "Your NosMate has returned to the Miniland.";

/// A partner sent back (`PARTNER_MESSAGE_KICKED`), as [`PET_SENT_BACK`].
pub const PARTNER_SENT_BACK: &str = "Your Partner has returned to the Miniland.";

/// Another of its kind in the team (`PET_MESSAGE_ALREADY_IN_TEAM`), in the chat in red and in the middle.
pub const ALREADY_IN_TEAM: &str = "Your NosMate is already in the team.";

/// Its level above its owner's (`PET_SHOUTMESSAGE_HIGHER_LEVEL`), in the middle of the screen.
pub const HIGHER_LEVEL: &str = "Your NosMate's level is higher than yours!";

/// Where a team member stands next to its owner: a partner at x − 1, a pet at x + 1, both at y + 1; the owner's own
/// cell when that one is not walkable.
///
/// Source: reference server, the mate's teleport near its character.
#[must_use]
pub fn place_near(grid: &Grid, owner: CellPos, kind: CompanionKind) -> CellPos {
    let x = match kind {
        CompanionKind::Partner => owner.x.checked_sub(1),
        CompanionKind::Pet => owner.x.checked_add(1),
    };
    match (x, owner.y.checked_add(1)) {
        (Some(x), Some(y)) if grid.is_walkable(CellPos { x, y }) => CellPos { x, y },
        _ => owner,
    }
}

/// Who sees what a player's mates do: its map, or itself alone when it is an invisible game master; `None` off a
/// map.
#[must_use]
pub fn owner_audience(owner: &Player, key: PlayerKey) -> Option<Audience> {
    let instance = owner.instance()?;
    Some(if owner.flags.invisible {
        Audience::Player(key)
    } else {
        Audience::Instance(instance)
    })
}

/// The team members of `player`: kind and slot, their mate if any, whether they may stand on a map (alive, their
/// monster defined). Partner first.
fn team_of(ctx: &Ctx<'_>, player: PlayerKey) -> [Option<(CompanionRef, Option<MateKey>, bool)>; 2] {
    let view = ctx.view::<Reads>();
    let mut team = [None; 2];
    if let Some(companions) = ctx.player(player).and_then(Player::companions) {
        for (slot, record) in team.iter_mut().zip(companions.team_members()) {
            // A companion whose monster is gone (inert, D67) stays off the map.
            let may_stand = record.is_alive() && view.monster(record.vnum).is_some();
            *slot = Some((record.at(), record.mate(), may_stand));
        }
    }
    team
}

/// Puts `player`'s living team members on its map next to it, those not there yet: [`Event::MateJoined`] for each.
/// Whether any was placed.
pub(crate) fn place_team(ctx: &mut Ctx<'_>, player: PlayerKey, at: Location) -> bool {
    let Some(grid) = ctx.view::<Reads>().grid(at.map) else {
        return false;
    };
    let direction = ctx.player(player).map_or(0, |p| p.direction);
    let mut placed = false;
    for (companion, mate, may_stand) in team_of(ctx, player).into_iter().flatten() {
        if let Some(mate) = mate.filter(|&mate| ctx.mate(mate).is_some()) {
            if mate.instance() == at.instance {
                continue;
            }
            // Left on another instance (a fault between the leave and the join): taken off it.
            ctx.remove_mate(mate);
        }
        if !may_stand {
            continue;
        }
        let new = NewMate {
            owner: player,
            companion,
            cell: place_near(grid, at.cell, companion.kind),
            direction,
        };
        if let Ok(key) = ctx.spawn_mate(new) {
            placed = true;
            // Its sheet before anything shows it (`in 2`'s gauges, the windows).
            crate::sheet::rebuild(ctx, key);
            ctx.emit(Event::MateJoined { mate: key });
        }
    }
    crate::skills::sync_owner_buffs(ctx, player);
    placed
}

/// The map join slot of the mates: the joiner's living team members stand next to it, then it gets every mate of
/// the map (`in 2`), its own mates' `ctl` and `cond`, its windows again when a member was placed (their IDs are the
/// map's), and the party list (`pinit`, `pst`) when it has a team on the map.
///
/// Source: reference server, map join's party information (each living team member teleported next to its owner,
/// standing, `in`, `ctl`, `cond`; the party list) and the other players' mates sent after each player's `in`. Ours:
/// the party list follows the mates (the reference server sends `pst` first: its mates keep their IDs, ours are the
/// map's, so a mate is drawn before anything names it).
pub fn join_with_owner(ctx: &mut Ctx<'_>, player: PlayerKey) {
    let Some(at) = ctx.player(player).and_then(Player::location) else {
        return;
    };
    let placed = place_team(ctx, player, at);
    look::send_all_in(ctx, player, at.instance);
    let team = look::team_on_map(ctx.world(), player);
    for mate in team.into_iter().flatten() {
        send_control(ctx, player, mate);
    }
    if placed {
        look::send_windows(ctx, player, None);
    }
    if team.iter().any(Option::is_some) {
        look::send_party(ctx, player);
    }
    crate::skills::send_pet_skill(ctx, player);
    if let Some(partner) = team
        .first()
        .copied()
        .flatten()
        .and_then(|mate| ctx.mate(mate).map(game_api::Mate::companion))
        .filter(|&at| {
            ctx.player(player)
                .and_then(Player::companions)
                .and_then(|c| c.get(at))
                .is_some_and(|record| record.live.transformed)
        })
    {
        crate::cards::send_card_skills(ctx, player, partner);
    }
}

/// `ctl` and `cond` of `player`'s own mate: the client lets the player drive it.
///
/// Source: reference server, the mate control packet (`ctl 2 <id> 3 0`) and the mate's `cond` (free to attack and
/// move, its speed).
pub fn send_control(ctx: &mut Ctx<'_>, player: PlayerKey, mate: MateKey) {
    let Some(id) = ctx.mate(mate).map(|m| m.client_id().get()) else {
        return;
    };
    ctx.send(player, &Control::of(id));
    send_condition(ctx, player, mate);
}

/// `cond 2` of `player`'s own mate: whether it may attack and move, and its speed, from its sheet (its buffs' states
/// and speed included).
///
/// Source: reference server, the mate's `cond` (its `CanAttack`, `CanMove` and speed).
pub fn send_condition(ctx: &mut Ctx<'_>, player: PlayerKey, mate: MateKey) {
    let Some((id, at)) = ctx
        .world()
        .mate_record(mate)
        .map(|(m, record)| (m.client_id().get(), record.at()))
    else {
        return;
    };
    let shown = crate::sheet::numbers(ctx, player, at);
    ctx.send(player, &condition(id, shown));
}

/// The `cond 2` of a mate known by `id` that shows `shown`.
#[must_use]
pub const fn condition(id: u32, shown: crate::sheet::Shown) -> Condition {
    Condition {
        entity: EntityRef::npc(id),
        cannot_attack: shown.cannot_attack,
        cannot_move: shown.cannot_move,
        speed: shown.speed,
    }
}

/// On [`Event::JoinedMap`]: the other players of the map get the joiner's mates (`in 2`), after its own `in` (the
/// presence system's, registered before). Nothing for an invisible game master's.
///
/// Source: reference server, map join (the joiner's `in`, then its mates' to the map).
pub fn show_to_others(ctx: &mut Ctx<'_>, event: &Event) {
    let Event::JoinedMap { player } = *event else {
        return;
    };
    let Some(instance) = ctx
        .player(player)
        .filter(|p| !p.flags.invisible)
        .and_then(Player::instance)
    else {
        return;
    };
    for mate in look::team_on_map(ctx.world(), player).into_iter().flatten() {
        look::send_in(ctx, Audience::InstanceExcept(instance, player), mate);
    }
}

/// On [`Event::VisibilityChanged`]: a game master's mates on its map leave the others' view with it (`out 2`) when it
/// turns invisible, or are drawn to them again (`in 2`) when it shows again; it keeps seeing them.
///
/// Source: reference server, the game master's `invisible` command (`out` to the others, or `in` again) applied to
/// what an invisible game master brings: its mates are hidden as itself (`docs/spec/world/visibility.md` §4).
pub fn on_visibility_changed(ctx: &mut Ctx<'_>, event: &Event) {
    let Event::VisibilityChanged { player, invisible } = *event else {
        return;
    };
    let Some(instance) = ctx.player(player).and_then(Player::instance) else {
        return;
    };
    let others = Audience::InstanceExcept(instance, player);
    for mate in look::team_on_map(ctx.world(), player).into_iter().flatten() {
        if invisible {
            if let Some(id) = ctx.mate(mate).map(|m| m.client_id().get()) {
                ctx.broadcast(
                    others,
                    &EntityOut {
                        entity: EntityRef::npc(id),
                    },
                );
            }
        } else {
            look::send_in(ctx, others, mate);
        }
    }
}

/// On [`Event::LeftMap`]: the owner's mates leave its map with it; the players left there get their `out 2` (none
/// for an invisible game master's).
///
/// Source: reference server, map leave (each team member removed from the map, its `out` to the others).
pub fn leave_with_owner(ctx: &mut Ctx<'_>, event: &Event) {
    let Event::LeftMap { player, from } = *event else {
        return;
    };
    let invisible = ctx.player(player).is_some_and(|p| p.flags.invisible);
    for (_, mate, _) in team_of(ctx, player).into_iter().flatten() {
        let Some(mate) = mate else {
            continue;
        };
        take_off(ctx, mate, (!invisible).then_some(Audience::Instance(from.instance)));
    }
}

/// Takes a mate off its map; `audience` gets its `out 2`.
pub(crate) fn take_off(ctx: &mut Ctx<'_>, mate: MateKey, audience: Option<Audience>) {
    let Some(removed) = ctx.remove_mate(mate) else {
        return;
    };
    if let Some(audience) = audience {
        let out = EntityOut {
            entity: EntityRef::npc(removed.client_id().get()),
        };
        ctx.broadcast(audience, &out);
    }
}

/// The map tick: a living team member left `follow_distance` cells or more behind its owner (octile distance) is placed
/// next to it again, and the map gets its `tp` (a fallen one waits where it fell for its revival).
///
/// Source: here (`docs/plan/phase-6.md`, D116): the client walks the mates itself; the reference server teleports
/// only its summoned wolf back (more than 20 cells away, `tp`), a mate the client lost would stay where it is.
pub fn tick(ctx: &mut Ctx<'_>, instance: MapInstanceId) {
    let follow = u32::from(ctx.view::<Reads>().companions().limits().follow_distance);
    let at = |ctx: &Ctx<'_>, index: usize| {
        ctx.world()
            .instance(instance)
            .and_then(|map| map.players().get(index).copied())
    };
    let mut index = 0;
    while let Some(player) = at(ctx, index) {
        index += 1;
        if ctx.player(player).and_then(Player::companions).is_none() {
            continue;
        }
        let now = ctx.now();
        for mate in look::team_on_map(ctx.world(), player).into_iter().flatten() {
            bring_back(ctx, player, mate, follow);
            if let Some(at) = ctx.mate(mate).map(game_api::Mate::companion) {
                crate::cards::send_ready(ctx, player, at, now);
            }
        }
    }
}

fn bring_back(ctx: &mut Ctx<'_>, player: PlayerKey, mate: MateKey, follow: u32) {
    let Some(owner) = ctx.player(player).and_then(Player::location) else {
        return;
    };
    let Some((cell, kind, id)) = ctx
        .mate(mate)
        .map(|m| (m.cell(), m.companion().kind, m.client_id().get()))
    else {
        return;
    };
    if rules::position::octile_distance(cell, owner.cell) < follow {
        return;
    }
    // A fallen mate waiting for its saver stays where it fell: its revival places it. Its record is looked up only
    // here, for a mate out of range (the tick visits every team mate).
    if !ctx
        .world()
        .mate_record(mate)
        .is_some_and(|(_, record)| record.is_alive())
    {
        return;
    }
    let Some(grid) = ctx.view::<Reads>().grid(owner.map) else {
        return;
    };
    let to = place_near(grid, owner.cell, kind);
    if ctx.move_mate(mate, to).is_err() {
        return;
    }
    let Some(audience) = ctx.player(player).and_then(|p| owner_audience(p, player)) else {
        return;
    };
    let tp = Teleported {
        entity: EntityRef::npc(id),
        x: to.x,
        y: to.y,
        unknown_4: 0,
    };
    ctx.broadcast(audience, &tp);
}

/// `n_run 4 <action> 3 <id>`: a mate's actions outside the Miniland. Send back: the question (4), the bar (5), back to
/// the kennel when it is over (6); summon a kennel companion: the bar (7), into the team when it is over (9). The
/// Miniland's own actions (2, 3) do nothing here, as anywhere outside it; another run kind is not ours.
///
/// Source: reference server, the mate dialog handler, its send back and summon events.
///
/// # Errors
/// [`PacketError::Malformed`] when the line is not an `n_run`; [`PacketError::NotNow`] when the player stands on no
/// map, or names no companion of its own.
pub fn dialog(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let run: DialogRun = game_api::decode(line)?;
    if run.run != DialogRun::MATE {
        return Ok(());
    }
    ctx.player(player)
        .and_then(Player::instance)
        .ok_or(PacketError::NotNow)?;
    let id = run
        .id
        .and_then(|id| u32::try_from(id).ok())
        .ok_or(PacketError::NotNow)?;
    let companion = look::by_window_id(ctx.world(), player, id).ok_or(PacketError::NotNow)?;
    let record = ctx
        .player(player)
        .and_then(Player::companions)
        .and_then(|c| c.get(companion))
        .ok_or(PacketError::NotNow)?;
    if !record.is_alive() {
        return Ok(());
    }
    let in_team = record.in_team;
    // An inert companion (its monster gone, D67) stays in the kennel.
    let defined = ctx.view::<Reads>().monster(record.vnum).is_some();
    match run.action {
        mate_action::KICK_FROM_ANYWHERE if in_team => {
            let arguments = [
                i64::from(DialogRun::MATE),
                i64::from(mate_action::TRIGGER_KICK),
                3,
                i64::from(id),
            ];
            let question = Question {
                answer: DialogAnswer {
                    header: "n_run",
                    arguments: Cow::Borrowed(&arguments),
                },
                message: ChatText::new(ASK_SEND_BACK),
            };
            ctx.send(player, &question);
        }
        mate_action::TRIGGER_KICK if in_team => start_bar(ctx, player, companion, id, false),
        mate_action::KICK if in_team && bar_over(ctx, player, companion, false) => {
            send_back(ctx, player, companion);
        }
        mate_action::TRIGGER_SUMMON if !in_team && defined => {
            if already_in_team(ctx, player, companion.kind) {
                return Ok(());
            }
            start_bar(ctx, player, companion, id, true);
        }
        mate_action::SUMMON if !in_team && defined && bar_over(ctx, player, companion, true) => {
            summon(ctx, player, companion);
        }
        _ => {}
    }
    Ok(())
}

/// The bar of a send back or summon: `delay` with the client's answer to send at its end, the order kept with its end.
fn start_bar(ctx: &mut Ctx<'_>, player: PlayerKey, companion: CompanionRef, id: u32, summon: bool) {
    let ready_at = ctx.now().plus_millis(BAR_MS);
    if let Some(delay) = ctx.player_mut(player).and_then(Player::team_delay_mut) {
        *delay = Some(TeamDelay {
            companion,
            summon,
            ready_at,
        });
    }
    let action = if summon { mate_action::SUMMON } else { mate_action::KICK };
    let argument = format!("#n_run^{}^{action}^3^{id}", DialogRun::MATE);
    let bar = Delay {
        ms: u32::try_from(BAR_MS).unwrap_or(u32::MAX),
        kind: if summon { SUMMON_BAR } else { SEND_BACK_BAR },
        argument: &argument,
    };
    ctx.send(player, &bar);
}

/// Whether the bar of this order is over: then it is taken (one bar, one order).
///
/// Source: reference server, its delayed actions (an action is done once, after its time).
fn bar_over(ctx: &mut Ctx<'_>, player: PlayerKey, companion: CompanionRef, summon: bool) -> bool {
    let now = ctx.now();
    let Some(delay) = ctx.player_mut(player).and_then(Player::team_delay_mut) else {
        return false;
    };
    let over = delay.is_some_and(|d| d.companion == companion && d.summon == summon && d.ready_at <= now);
    if over {
        *delay = None;
    }
    over
}

/// Another companion of `kind` in the team: the player is told, in the chat in red and in the middle.
fn already_in_team(ctx: &mut Ctx<'_>, player: PlayerKey, kind: CompanionKind) -> bool {
    let taken = ctx
        .player(player)
        .and_then(Player::companions)
        .is_some_and(|c| c.team(kind).is_some());
    if taken {
        tell(ctx, player, ALREADY_IN_TEAM, true);
    }
    taken
}

/// `text` to `player` in the chat in red.
pub fn tell_chat(ctx: &mut Ctx<'_>, player: PlayerKey, text: &str) {
    if let Some(character) = ctx.player(player).map(Player::character) {
        let line = Speech {
            speaker: EntityRef::player(character),
            color: ChatColor::RED,
            message: ChatText::new(text),
        };
        ctx.send(player, &line);
    }
}

/// `text` to `player`: in the middle of the screen, and in the chat in red when `chat`.
pub fn tell(ctx: &mut Ctx<'_>, player: PlayerKey, text: &str, chat: bool) {
    if chat && let Some(character) = ctx.player(player).map(Player::character) {
        let line = Speech {
            speaker: EntityRef::player(character),
            color: ChatColor::RED,
            message: ChatText::new(text),
        };
        ctx.send(player, &line);
    }
    let line = ScreenMessage {
        kind: MessageKind::Middle,
        message: ChatText::new(text),
    };
    ctx.send(player, &line);
}

/// A team member back to the kennel: off the map (`out 2`), out of the team, its window and the party list again,
/// and the message.
///
/// Source: reference server, the mate leave team event (removed from the map, `out`, the lists, the party) and the
/// kick's messages.
pub fn send_back(ctx: &mut Ctx<'_>, player: PlayerKey, companion: CompanionRef) {
    leave_team(ctx, player, companion);
    let text = match companion.kind {
        CompanionKind::Pet => PET_SENT_BACK,
        CompanionKind::Partner => PARTNER_SENT_BACK,
    };
    tell(ctx, player, text, true);
}

/// A team member out of the team, without a message: a transformed partner turned back without being drawn again,
/// its owner's buffs ended, off the map (`out 2`), a pet's skill off the bar (`petski -2`, `pet_cool2`), its window,
/// the party list ([`Event::CompanionChanged`]).
///
/// Source: reference server, the mate leave team event (removed from the map, `out`, the partner card taken off, the
/// pet's owner buffs and skill bar emptied, the lists, the party).
pub fn leave_team(ctx: &mut Ctx<'_>, player: PlayerKey, companion: CompanionRef) {
    crate::cards::on_leave_team(ctx, player, companion);
    let mate = ctx
        .player(player)
        .and_then(Player::companions)
        .and_then(|c| c.get(companion))
        .and_then(game_api::Companion::mate);
    if let Some(mate) = mate {
        let audience = ctx.player(player).and_then(|p| owner_audience(p, player));
        take_off(ctx, mate, audience);
    }
    if let Some(companions) = ctx.player_mut(player).map(Player::companions_mut) {
        let _ = companions.set_team(companion, false);
    }
    crate::skills::sync_owner_buffs(ctx, player);
    if companion.kind == CompanionKind::Pet {
        crate::skills::clear_pet_skill(ctx, player);
    }
    ctx.emit(Event::CompanionChanged { player, companion });
    look::send_windows(ctx, player, None);
    look::send_party(ctx, player);
}

/// A kennel companion into the team, after the checks a summon repeats (its level, another of its kind): placed next
/// to its owner, drawn to the map, its control, its windows, the party list ([`Event::CompanionChanged`],
/// [`Event::MateJoined`]).
///
/// Source: reference server, the mate summon event.
pub fn summon(ctx: &mut Ctx<'_>, player: PlayerKey, companion: CompanionRef) {
    let Some(p) = ctx.player(player) else {
        return;
    };
    let gm = p.role().is_game_master();
    let owner_level = p.levels.level;
    let Some(level) = p.companions().and_then(|c| c.get(companion)).map(|r| r.level) else {
        return;
    };
    if !gm && level > owner_level {
        tell(ctx, player, HIGHER_LEVEL, false);
        return;
    }
    if already_in_team(ctx, player, companion.kind) {
        return;
    }
    join_team(ctx, player, companion);
}

/// A companion into the team with no check but the team rule: on the map next to its owner when it stands on one,
/// drawn there, a pet's skill on the bar (`petski`, `pet_cool2`), then its windows and the party list.
///
/// Source: reference server, the mate join team event (the pet's owner buffs, then its skill and cooldown).
pub fn join_team(ctx: &mut Ctx<'_>, player: PlayerKey, companion: CompanionRef) {
    let joined = ctx
        .player_mut(player)
        .map(Player::companions_mut)
        .is_some_and(|c| c.set_team(companion, true).is_ok());
    if !joined {
        return;
    }
    ctx.emit(Event::CompanionChanged { player, companion });
    let Some(at) = ctx.player(player).and_then(Player::location) else {
        return;
    };
    place_team(ctx, player, at);
    let mate = ctx
        .player(player)
        .and_then(Player::companions)
        .and_then(|c| c.get(companion))
        .and_then(game_api::Companion::mate);
    if let Some(mate) = mate {
        if let Some(audience) = ctx.player(player).and_then(|p| owner_audience(p, player)) {
            look::send_in(ctx, audience, mate);
        }
        send_control(ctx, player, mate);
        if companion.kind == CompanionKind::Pet {
            crate::skills::send_pet_skill(ctx, player);
        }
    }
    look::send_windows(ctx, player, None);
    look::send_party(ctx, player);
}
