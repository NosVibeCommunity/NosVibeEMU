//! A small content set, a test system that speaks stand-in packets, and a harness that drives one shard.
//!
//! The packets here are stand-ins (plain text lines), not the game's: `packets` gets the real ones (task 2.3).

use content::{CellPos, Content, ContentBuilder, Grid, MapDoc, MapFlag};
use game_api::{
    Access, ChatForm, CommandCall, CommandError, CommandSpec, Ctx, Event, EventKind, MapJoinSlot, PacketError,
    Registrar, Registry, RegistryBuilder, Request, SystemTimer, TimerTarget, WorldEntrySlot,
};
use ids::{AccountId, ChannelId, CharacterId, Class, Gender, HairColor, HairStyle, MapId};
use proto::Region;
use proto::channel::ChannelDecoder;
use shard::{
    CharacterRecord, CommandCaller, CommandId, Inbound, Outbound, PacketBatch, PacketQueues, Shard, ShardConfig,
};
use std::collections::BTreeMap;
use std::sync::Arc;
use world::{Audience, GameTime, PlayerKey, Role, SessionId};

pub const CHANNEL: ChannelId = ChannelId::new(1);
pub const TOWN: MapId = MapId::new(1);
pub const FIELD: MapId = MapId::new(2);
pub const SAFE: MapId = MapId::new(3);
/// A map whose join sequence breaks (the probe panics there).
pub const DUNGEON: MapId = MapId::new(5);
/// Not a base map: nothing is saved there.
pub const CAVE: MapId = MapId::new(6);
/// The town's twin, linked to it (its players hear the town's and the other way round), drawn on the town's grid.
pub const TWIN: MapId = MapId::new(7);

pub const fn cell(x: u16, y: u16) -> CellPos {
    CellPos::new(x, y)
}

/// Six maps, the town linked to its twin; the safe place is (1, 1) of the safe room; idle 300 s, saves every 300 s.
pub fn content() -> Arc<Content> {
    content_with_safe(SAFE)
}

/// The same maps with another safe map.
pub fn content_with_safe(safe: MapId) -> Arc<Content> {
    content_variant(safe, TOWN_GRID, true)
}

/// The town's grid: (2, 1) is blocked.
pub const TOWN_GRID: &str = "......\n..#...\n......\n......";

/// The maps of [`content`] with the town drawn as `town` and, unless `field`, without the field: what a reload may
/// change under players (a shard restored from a snapshot on it stands where it stood).
pub fn content_variant(safe: MapId, town: &str, field: bool) -> Arc<Content> {
    content_with(safe, town, field, |_| {})
}

/// [`content_variant`] with world settings changed by `world`.
pub fn content_with(safe: MapId, town: &str, field: bool, world: impl FnOnce(&mut content::WorldDoc)) -> Arc<Content> {
    content_built(safe, town, field, Twin::Linked(1), world)
}

/// [`content`] with the twin drawn as client map `twin`.
pub fn content_with_twin_on(twin: u16) -> Arc<Content> {
    content_built(SAFE, TOWN_GRID, true, Twin::Linked(twin), |_| {})
}

/// [`content`] with the twin, not linked to the town.
pub fn content_with_twin_unlinked() -> Arc<Content> {
    content_built(SAFE, TOWN_GRID, true, Twin::Unlinked, |_| {})
}

/// [`content`] without the twin: the town is linked to nothing.
pub fn content_without_twin() -> Arc<Content> {
    content_built(SAFE, TOWN_GRID, true, Twin::None, |_| {})
}

/// The twin of the town in a content set.
#[derive(Clone, Copy)]
enum Twin {
    /// Drawn as this client map, linked to the town.
    Linked(u16),
    /// On the town's grid, not linked.
    Unlinked,
    /// No twin.
    None,
}

fn content_built(
    safe: MapId,
    town: &str,
    field: bool,
    twin: Twin,
    world: impl FnOnce(&mut content::WorldDoc),
) -> Arc<Content> {
    let base = |id: u16| MapDoc {
        flags: vec![MapFlag::Base],
        ..MapDoc::new(id, 1000 + u32::from(id), u32::from(id))
    };
    let mut settings = content::testing::world_doc(safe.get(), (1, 1));
    world(&mut settings);
    let mut builder = ContentBuilder::new(settings)
        .grid(1, Grid::from_text(town).unwrap())
        .grid(3, Grid::from_text("...\n...\n...").unwrap())
        .grid(5, Grid::from_text("...\n...").unwrap())
        .grid(6, Grid::from_text("...\n...").unwrap())
        .map(MapDoc {
            linked: matches!(twin, Twin::Linked(_)).then_some(TWIN.get()),
            ..base(1)
        })
        .map(base(3))
        .map(base(5))
        .map(MapDoc::new(6, 1006, 6));
    match twin {
        Twin::Linked(client_map) => {
            builder = builder.map(MapDoc {
                client_map: Some(client_map),
                linked: Some(TOWN.get()),
                ..base(7)
            });
        }
        Twin::Unlinked => {
            builder = builder.map(MapDoc {
                client_map: Some(1),
                ..base(7)
            });
        }
        Twin::None => {}
    }
    if field {
        builder = builder
            .grid(2, Grid::from_text("........\n........").unwrap())
            .map(base(2));
    }
    Arc::new(builder.build().unwrap())
}

/// The registry of the test systems.
pub fn registry() -> Arc<Registry> {
    let mut builder = RegistryBuilder::new();
    builder.add("probe", probe);
    Arc::new(builder.build().unwrap())
}

/// The probe and `drawn`, a system that draws the map's entities.
pub fn registry_with_entities() -> Arc<Registry> {
    let mut builder = RegistryBuilder::new();
    builder.add("probe", probe);
    builder.add("drawn", drawn);
    Arc::new(builder.build().unwrap())
}

std::thread_local! {
    /// Whether `drawn`'s entity slot breaks.
    pub static ENTITIES_BREAK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// The instance `mark` noted.
    static MARKED: std::cell::Cell<Option<world::MapInstanceId>> = const { std::cell::Cell::new(None) };
}

/// Draws a portal (`gp <map>`) and an NPC (`npc <map>`, a shared listing: once for the instance in a redraw) for each
/// joiner, and a map object (`obj`, not an entity slot). Its NPC slot panics in the town while [`ENTITIES_BREAK`] is set.
pub fn drawn(r: &mut Registrar<'_>) {
    r.map_join(MapJoinSlot::Npcs, |ctx, player| {
        let map = ctx
            .player(player)
            .and_then(|p| p.location())
            .map_or(0, |at| at.map.get());
        assert!(
            !(ENTITIES_BREAK.with(std::cell::Cell::get) && map == TOWN.get()),
            "the NPCs broke"
        );
        ctx.send_listing_text(player, &format!("npc {map}"));
    });
    r.map_join(MapJoinSlot::Portals, |ctx, player| {
        let map = ctx
            .player(player)
            .and_then(|p| p.location())
            .map_or(0, |at| at.map.get());
        ctx.send_text(player, &format!("gp {map}"));
    });
    r.map_join(MapJoinSlot::MapObjects, |ctx, player| ctx.send_text(player, "obj"));
}

/// A system that speaks stand-in packets, in the shapes later systems will have.
pub fn probe(r: &mut Registrar<'_>) {
    // Registered out of order on purpose: the slot order decides what is sent first.
    r.map_join(MapJoinSlot::At, send_at);
    r.map_join(MapJoinSlot::CharacterInfo, send_info);
    r.world_entry(WorldEntrySlot::Gold, |ctx, player| ctx.send_text(player, "gold 0"));
    r.on(EventKind::JoinedMap, joined);
    r.on(EventKind::LeftMap, left);
    r.packet("walk", walk);
    r.packet("go", go);
    r.packet("make", make);
    r.packet("boom", boom);
    r.packet("later", later);
    r.packet("echo", echo);
    r.packet("spin", spin);
    r.packet("doomed", doomed);
    r.packet("pin", pin);
    r.packet("unpin-boom", |ctx, _, _| {
        let key = PINNED.with(std::cell::Cell::get).expect("a pinned timer");
        assert!(ctx.cancel(key));
        panic!("unpinned");
    });
    r.packet("time-bomb", |ctx, player, _| {
        ctx.schedule(
            10,
            SystemTimer {
                handler: |_, _, _| panic!("the timer went off"),
                target: TimerTarget::Player(player),
                data: 0,
            },
        );
        Ok(())
    });
    r.packet("burst", |ctx, player, line| {
        // `burst <n>`: `n` requests at once (each is one settle step).
        let n: u32 = line
            .split(' ')
            .nth(1)
            .and_then(|w| w.parse().ok())
            .ok_or(PacketError::NotNow)?;
        for _ in 0..n {
            ctx.request(Request::Save { player });
        }
        Ok(())
    });
    r.packet("rejoin", |ctx, player, _| {
        ctx.request(Request::RejoinMap { player });
        Ok(())
    });
    r.packet("refresh", |ctx, player, _| {
        let instance = ctx
            .player(player)
            .and_then(|p| p.instance())
            .ok_or(PacketError::NotNow)?;
        ctx.request(Request::RefreshEntities { instance });
        Ok(())
    });
    // `mark`: notes the player's instance; `refresh-marked`: refreshes the noted one, wherever the player is.
    r.packet("mark", |ctx, player, _| {
        let instance = ctx
            .player(player)
            .and_then(|p| p.instance())
            .ok_or(PacketError::NotNow)?;
        MARKED.with(|marked| marked.set(Some(instance)));
        Ok(())
    });
    r.packet("refresh-marked", |ctx, _, _| {
        let instance = MARKED.with(std::cell::Cell::get).ok_or(PacketError::NotNow)?;
        ctx.request(Request::RefreshEntities { instance });
        Ok(())
    });
    // A durable action (D141): `attempt <delta>` changes the gold and holds its answer; busy while one is held.
    r.packet("attempt", |ctx, player, line| {
        let delta: i64 = line
            .split(' ')
            .nth(1)
            .and_then(|w| w.parse().ok())
            .ok_or(PacketError::NotNow)?;
        if ctx.durable(player).is_err() {
            ctx.send_text_now(player, "busy");
            return Ok(());
        }
        let Ok(gold) = ctx.change_gold(player, delta, "test attempt", Some("{\"roll\":1}")) else {
            ctx.send_text(player, "refused");
            return Ok(());
        };
        ctx.send_text(player, "map sees it");
        ctx.hold(player).send_text(&format!("gold {gold} 0"));
        ctx.hold(player).send_text("msg 0 done");
        Ok(())
    });
    // `joint <n>`: a durable action of two players (D156): both answers held until one joint save is stored.
    r.packet("joint", |ctx, player, line| {
        let other = line
            .split(' ')
            .nth(1)
            .and_then(|w| w.parse().ok())
            .and_then(|n| ctx.world().player_by_character(CharacterId::new(n)))
            .ok_or(PacketError::NotNow)?;
        if ctx.durable(player).is_err() || ctx.durable(other).is_err() {
            ctx.send_text_now(player, "busy");
            return Ok(());
        }
        ctx.hold(player).send_text("joint given");
        ctx.hold(other).send_text("joint taken");
        ctx.save_joint(player, other);
        Ok(())
    });
    // `blacklist <n>`: the player's social cache blacklists character `n` and notes a speaker used now.
    r.packet("blacklist", |ctx, player, line| {
        let other = line
            .split(' ')
            .nth(1)
            .and_then(|w| w.parse().ok())
            .ok_or(PacketError::NotNow)?;
        let now = ctx.now();
        let cache = ctx.social_mut().cache_mut(player);
        cache.blacklist.insert(CharacterId::new(other));
        cache.last_speaker = Some(now);
        Ok(())
    });
    // `tradeside <n>`: the player trades with character `n` and has listed one item (task 8.7, the recorder's trade).
    r.packet("tradeside", |ctx, player, line| {
        let other = line
            .split(' ')
            .nth(1)
            .and_then(|w| w.parse().ok())
            .ok_or(PacketError::NotNow)?;
        let side = ctx.player_mut(player).ok_or(PacketError::NotNow)?.trade_mut();
        side.partner = Some(CharacterId::new(other));
        side.gold = 25;
        side.registered = true;
        side.items.push(world::TradeItem {
            pocket: ids::Pocket::Main,
            slot: 3,
            item: ids::ItemInstanceId::new(77),
            amount: 4,
        });
        Ok(())
    });
    // `showcache`: the player's social cache as a line (`cache <blacklist> <last speaker>`).
    r.packet("showcache", |ctx, player, _| {
        let line = ctx.world().social().cache(player).map_or_else(
            || "cache none".to_owned(),
            |cache| {
                let list: Vec<String> = cache.blacklist.iter().map(|c| c.get().to_string()).collect();
                format!(
                    "cache {} {:?}",
                    list.join(","),
                    cache.last_speaker.map(game_api::GameTime::as_millis)
                )
            },
        );
        ctx.send_text(player, &line);
        Ok(())
    });
    // `finvite <n>`: stores a pending friend invitation from `player` to character `n` for 60 s.
    r.packet("finvite", |ctx, player, line| {
        let to = line
            .split(' ')
            .nth(1)
            .and_then(|w| w.parse().ok())
            .ok_or(PacketError::NotNow)?;
        let from = ctx.player(player).ok_or(PacketError::NotNow)?.character();
        let expires = ctx.now().plus_millis(60_000);
        ctx.social_mut()
            .invitations
            .invite(from, CharacterId::new(to), world::social::InviteKind::Friend, expires);
        Ok(())
    });
    // `faccept <n>`: consumes a pending friend invitation from character `n` to `player`.
    r.packet("faccept", |ctx, player, line| {
        let from = line
            .split(' ')
            .nth(1)
            .and_then(|w| w.parse().ok())
            .ok_or(PacketError::NotNow)?;
        let to = ctx.player(player).ok_or(PacketError::NotNow)?.character();
        let now = ctx.now();
        let ok = ctx
            .social_mut()
            .invitations
            .take(CharacterId::new(from), to, world::social::InviteKind::Friend, now);
        ctx.send_text(player, if ok { "accepted" } else { "missing" });
        Ok(())
    });
    // `groupcycle <n>`: forms a group with character `n`, then leaves it (advancing next_group).
    r.packet("groupcycle", |ctx, player, line| {
        let other_id = line
            .split(' ')
            .nth(1)
            .and_then(|w| w.parse().ok())
            .ok_or(PacketError::NotNow)?;
        let other = ctx
            .world()
            .player_by_character(CharacterId::new(other_id))
            .ok_or(PacketError::NotNow)?;
        let gid = ctx
            .social_mut()
            .groups
            .form(&[player, other])
            .ok_or(PacketError::NotNow)?;
        ctx.social_mut().groups.leave(player);
        ctx.send_text(player, &format!("group {}", gid.get()));
        Ok(())
    });
    // `reserve <key>`: asks the realm for a probe operation; its answer comes back as `Inbound::Realm`.
    r.packet("reserve", |ctx, player, line| {
        let key = line
            .split(' ')
            .nth(1)
            .and_then(|w| w.parse().ok())
            .ok_or(PacketError::NotNow)?;
        let character = ctx
            .player(player)
            .map(game_api::Player::character)
            .ok_or(PacketError::NotNow)?;
        ctx.realm(game_api::realm::RealmRequest::Reserve {
            character,
            op: game_api::realm::RealmOp::Probe {
                key,
                write: game_api::realm::RealmWrite::None,
            },
        });
        Ok(())
    });
    r.realm_answer(game_api::realm::RealmAnswerKind::Probe, |ctx, answer| {
        let Some(player) = answer.character().and_then(|c| ctx.world().player_by_character(c)) else {
            return;
        };
        match answer {
            game_api::realm::RealmAnswer::Reserved { op_id, op, .. } => {
                // Key 666: the handler breaks before it saves.
                if let game_api::realm::RealmOp::Probe { key: 666, .. } = op {
                    panic!("the reserved answer broke");
                }
                ctx.hold(player).send_text(&format!("reserved {}", op_id.0));
                ctx.save_with(player, *op_id, op.write());
            }
            game_api::realm::RealmAnswer::Refused { why, .. } => {
                ctx.send_text_now(player, &format!("refused {why:?}"));
            }
            _ => {}
        }
    });
    // `attempt-caused`: a durable action whose answer is held, then a packet to the player and an event whose
    // subscriber sends to the player and to its map (council P7B U2: the player's copies wait with the answer).
    r.packet("attempt-caused", |ctx, player, _| {
        if ctx.durable(player).is_err() {
            ctx.send_text_now(player, "busy");
            return Ok(());
        }
        let _ = ctx.change_gold(player, 1, "test attempt", None);
        ctx.hold(player).send_text("msg 0 done");
        ctx.send_text(player, "sent after the hold");
        ctx.emit(Event::TattooChanged { player });
        Ok(())
    });
    r.on(EventKind::TattooChanged, |ctx, event| {
        let Event::TattooChanged { player } = *event else {
            return;
        };
        ctx.send_text(player, "caused");
        if let Some(instance) = ctx.player(player).and_then(|p| p.instance()) {
            ctx.broadcast_text(Audience::Map(instance), "the map sees the change");
        }
    });
    // Holds an answer, then fails: nothing of it may remain.
    r.packet("attempt-boom", |ctx, player, _| {
        ctx.hold(player).send_text("never");
        panic!("the attempt broke");
    });
    r.packet("hop", |ctx, player, line| {
        let channel = line
            .split(' ')
            .nth(1)
            .and_then(|w| w.parse().ok())
            .ok_or(PacketError::NotNow)?;
        ctx.request(Request::MoveChannel {
            player,
            channel: ChannelId::new(channel),
        });
        Ok(())
    });
    r.on(EventKind::EnteredWorld, |ctx, event| {
        // `spin` loops: each EnteredWorld it emits raises another.
        if let Event::EnteredWorld { player } = *event
            && ctx.player(player).is_some_and(|p| p.flags.sitting)
        {
            ctx.emit(Event::EnteredWorld { player });
        }
    });
    r.command(CommandSpec {
        name: "players.count",
        summary: "how many players the shard has",
        aliases: &[],
        params: &[],
        reach: game_api::Reach::Every,
        chat: ChatForm::Generic,
        access: Access {
            role: Role::GameMaster,
            changes_state: false,
        },
        handler: count,
    });
    r.command(CommandSpec {
        name: "goto",
        summary: "moves a session's player to a map; answers where it ends up once the move ran",
        aliases: &[],
        params: &[],
        reach: game_api::Reach::Every,
        chat: ChatForm::Generic,
        access: Access {
            role: Role::GameMaster,
            changes_state: true,
        },
        handler: goto,
    });
    r.command(CommandSpec {
        name: "crash",
        summary: "panics",
        aliases: &[],
        params: &[],
        reach: game_api::Reach::Every,
        chat: ChatForm::Generic,
        access: Access {
            role: Role::Player,
            changes_state: true,
        },
        handler: |_, _| panic!("the command crashed"),
    });
}

/// `goto session=<n> map=<m>`: asks for a map change and answers, once it ran, `<map> <x> <y>` of where the player
/// stands then.
fn goto(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let args = call.args();
    let usage = |_| CommandError::Usage("goto session=<n> map=<m>");
    let session = args.required_number::<u64>("session").map_err(usage)?;
    let map = args.required_number::<u16>("map").map_err(usage)?;
    let player = ctx
        .world()
        .player_by_session(SessionId::new(session))
        .ok_or(CommandError::NotFound("player"))?;
    ctx.request(Request::ChangeMap {
        player,
        map: MapId::new(map),
        cell: None,
    });
    ctx.answer_when_settled(|ctx, session| {
        let session = SessionId::new(session.parse().map_err(|_| CommandError::Refused("no session"))?);
        let at = ctx
            .world()
            .player_by_session(session)
            .and_then(|key| ctx.player(key))
            .and_then(world::Player::location)
            .ok_or(CommandError::NotFound("player"))?;
        Ok(format!("{} {} {}", at.map.get(), at.cell.x, at.cell.y))
    });
    Ok(session.to_string())
}

fn name(ctx: &Ctx<'_>, player: PlayerKey) -> u64 {
    ctx.player(player).map_or(0, |p| p.character().get())
}

fn send_info(ctx: &mut Ctx<'_>, player: PlayerKey) {
    let text = format!("c_info {}", name(ctx, player));
    ctx.send_text(player, &text);
}

fn send_at(ctx: &mut Ctx<'_>, player: PlayerKey) {
    let location = ctx.player(player).and_then(|p| p.location()).unwrap();
    // Joining the dungeon fails while the probe is armed: a map whose join sequence breaks.
    assert!(location.map != DUNGEON, "the dungeon's join broke");
    let text = format!("at {} {} {}", location.map.get(), location.cell.x, location.cell.y);
    ctx.send_text(player, &text);
}

fn joined(ctx: &mut Ctx<'_>, event: &Event) {
    let Event::JoinedMap { player } = *event else { return };
    let instance = ctx.player(player).and_then(|p| p.instance()).unwrap();
    let me = name(ctx, player);
    ctx.broadcast_text(Audience::MapExcept(instance, player), &format!("in {me}"));
    let others: Vec<u64> = ctx
        .world()
        .instance(instance)
        .unwrap()
        .players()
        .iter()
        .filter(|&&other| other != player)
        .map(|&other| name(ctx, other))
        .collect();
    for other in others {
        ctx.send_text(player, &format!("in {other}"));
    }
}

fn left(ctx: &mut Ctx<'_>, event: &Event) {
    let Event::LeftMap { player, from } = *event else {
        return;
    };
    let me = name(ctx, player);
    ctx.broadcast_text(Audience::Map(from.instance), &format!("out {me}"));
}

/// `walk <x> <y>`: moves on the map and tells the others.
fn walk(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let mut words = line.split(' ').skip(1).map(str::parse::<u16>);
    let (Some(Ok(x)), Some(Ok(y))) = (words.next(), words.next()) else {
        return Err(PacketError::NotNow);
    };
    let location = ctx
        .player(player)
        .and_then(|p| p.location())
        .ok_or(PacketError::NotNow)?;
    ctx.move_player(player, cell(x, y)).map_err(|_| PacketError::NotNow)?;
    let me = name(ctx, player);
    ctx.broadcast_text(
        Audience::MapExcept(location.instance, player),
        &format!("mv {me} {x} {y}"),
    );
    Ok(())
}

/// `go <map> [<x> <y>]`: asks for a map change.
fn go(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let numbers: Vec<u16> = line.split(' ').skip(1).filter_map(|w| w.parse().ok()).collect();
    let (map, cell) = match numbers[..] {
        [map] => (map, None),
        [map, x, y] => (map, Some(cell(x, y))),
        _ => return Err(PacketError::NotNow),
    };
    ctx.request(Request::ChangeMap {
        player,
        map: MapId::new(map),
        cell,
    });
    Ok(())
}

/// `boom`: asks for a map change, then panics: the request must not run.
fn boom(ctx: &mut Ctx<'_>, player: PlayerKey, _: &str) -> Result<(), PacketError> {
    ctx.request(Request::ChangeMap {
        player,
        map: FIELD,
        cell: None,
    });
    panic!("boom");
}

/// `later <ms>`: says `ding` to the player `<ms>` milliseconds later.
fn later(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let delay = line
        .split(' ')
        .nth(1)
        .and_then(|w| w.parse().ok())
        .ok_or(PacketError::NotNow)?;
    ctx.schedule(
        delay,
        SystemTimer {
            handler: |ctx, target, data| {
                if let TimerTarget::Player(player) = target
                    && ctx.player(player).is_some()
                {
                    ctx.send_text(player, &format!("ding {data}"));
                }
            },
            target: TimerTarget::Player(player),
            data: delay,
        },
    );
    Ok(())
}

std::thread_local! {
    /// The timer `pin` scheduled last.
    static PINNED: std::cell::Cell<Option<world::TimerKey>> = const { std::cell::Cell::new(None) };
}

/// `ding <data>` to the player the timer is about, if it is still there.
fn ding(ctx: &mut Ctx<'_>, target: TimerTarget, data: u64) {
    if let TimerTarget::Player(player) = target
        && ctx.player(player).is_some()
    {
        ctx.send_text(player, &format!("ding {data}"));
    }
}

/// `doomed`: says so, schedules a `ding 7` in 10 ms, then panics: neither must happen.
fn doomed(ctx: &mut Ctx<'_>, player: PlayerKey, _: &str) -> Result<(), PacketError> {
    ctx.send_text(player, "doomed");
    ctx.schedule(
        10,
        SystemTimer {
            handler: ding,
            target: TimerTarget::Player(player),
            data: 7,
        },
    );
    panic!("doomed");
}

/// `pin <ms>`: a `ding <ms>` in `<ms>` milliseconds, its key kept for `unpin-boom`.
fn pin(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let delay = line
        .split(' ')
        .nth(1)
        .and_then(|w| w.parse().ok())
        .ok_or(PacketError::NotNow)?;
    let key = ctx.schedule(
        delay,
        SystemTimer {
            handler: ding,
            target: TimerTarget::Player(player),
            data: delay,
        },
    );
    PINNED.with(|pinned| pinned.set(Some(key)));
    Ok(())
}

/// `echo <text>`: the typed send path (a hand-written stand-in packet).
fn echo(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let echoed: Echo<'_> = game_api::decode(line)?;
    ctx.send(player, &echoed);
    Ok(())
}

/// `spin`: starts an endless chain of events.
fn spin(ctx: &mut Ctx<'_>, player: PlayerKey, _: &str) -> Result<(), PacketError> {
    if let Some(p) = ctx.player_mut(player) {
        p.flags.sitting = true;
    }
    ctx.emit(Event::EnteredWorld { player });
    Ok(())
}

fn count(ctx: &mut Ctx<'_>, _: CommandCall<'_>) -> Result<String, CommandError> {
    Ok(ctx.world().player_count().to_string())
}

/// A stand-in packet: `echo` and the rest of the line.
#[derive(Debug)]
pub struct Echo<'a>(&'a str);

impl<'a> proto::Fields<'a> for Echo<'a> {
    fn encode_fields(&self, w: &mut proto::Writer<'_>) {
        w.push_str(self.0);
    }

    fn decode_fields(r: &mut proto::Reader<'a>) -> Result<Self, proto::DecodeError> {
        Ok(Self(r.rest().unwrap_or_default()))
    }
}

impl<'a> proto::Packet<'a> for Echo<'a> {
    const HEADER: &'static str = "echo";
}

/// `make <vnum> [amount]`: a new item into the etc pocket, numbered from the shard's block and logged as created
/// (the stand-in of a game master's item command, task 4.7).
fn make(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let mut words = line.split(' ').skip(1);
    let vnum: u32 = words.next().and_then(|w| w.parse().ok()).ok_or(PacketError::NotNow)?;
    let amount: u16 = words.next().and_then(|w| w.parse().ok()).unwrap_or(1);
    let id = ctx
        .new_item_id(ids::ItemVnum::new(vnum))
        .map_err(|_| PacketError::NotNow)?;
    let now = ctx.now();
    let items = ctx.player_mut(player).ok_or(PacketError::NotNow)?.items_mut();
    let item = world::items::ItemInstance::new(id, ids::ItemVnum::new(vnum), amount);
    items.add(item, ids::Pocket::Etc, 99).map_err(|_| PacketError::NotNow)?;
    items.log(world::items::ItemEvent {
        at: now,
        kind: world::items::ItemEventKind::Created,
        item: Some(id),
        vnum: ids::ItemVnum::new(vnum),
        amount,
        source: "make".into(),
        detail: None,
    });
    Ok(())
}

/// A character stored on `map`, `cell`.
pub fn record(n: u64, map: MapId, at: CellPos) -> CharacterRecord {
    CharacterRecord {
        id: CharacterId::new(n),
        name: format!("C{n}").into(),
        class: Class::Archer,
        gender: Gender::Female,
        hair_style: HairStyle::new(1),
        hair_color: HairColor::new(2),
        level: 10,
        job_level: 5,
        hero_level: 0,
        hp: 500,
        mp: 300,
        map,
        cell: at,
        items: Box::default(),
        progress: Default::default(),
        save_version: 3,
    }
}

/// Lines sessions queued, as the host's inbound queues hold them.
#[derive(Debug, Default)]
pub struct Queues(BTreeMap<SessionId, PacketBatch>);

impl PacketQueues for Queues {
    fn take(&mut self, session: SessionId, batch: &mut PacketBatch) {
        if let Some(queued) = self.0.get_mut(&session) {
            core::mem::swap(queued, batch);
        }
    }
}

/// One shard driven by hand, its output decoded per session.
pub struct Harness {
    pub shard: Shard,
    pub queues: Queues,
    pub now: GameTime,
    /// Every line each session received, in order.
    pub received: BTreeMap<u64, Vec<String>>,
    /// Every outbound message, in order, but the realm's.
    pub outbound: Vec<Outbound>,
    /// The requests to the realm, in order (`Outbound::Realm`): kept apart, so that a test of saves or exits does not
    /// see the presence reports.
    pub realm: Vec<game_api::realm::RealmRequest>,
}

impl Harness {
    pub fn new(content: Arc<Content>, registry: Arc<Registry>, seed: u64) -> Self {
        let config = ShardConfig {
            index: 0,
            channels: vec![CHANNEL],
            seed,
            tick_ms: 100,
            wall_start_us: 0,
        };
        Self {
            shard: Shard::new(config, content, registry),
            queues: Queues::default(),
            now: GameTime::ZERO,
            received: BTreeMap::new(),
            outbound: Vec::new(),
            realm: Vec::new(),
        }
    }

    pub fn standard() -> Self {
        Self::new(content(), registry(), 7)
    }

    pub fn handle(&mut self, message: Inbound) {
        self.shard.handle(message, self.now, &mut self.queues);
        self.finish_step();
    }

    /// Character `n` enters on session `n` as a player.
    pub fn enter(&mut self, n: u64, map: MapId, at: CellPos) {
        self.enter_as(n, Role::Player, record(n, map, at));
    }

    pub fn enter_as(&mut self, n: u64, role: Role, character: CharacterRecord) {
        self.enter_above(n, role, character, 0);
    }

    /// Character `n` enters, its save versions numbered above `save_floor` (a takeover).
    pub fn enter_above(&mut self, n: u64, role: Role, character: CharacterRecord, save_floor: u64) {
        self.handle(Inbound::Enter {
            session: SessionId::new(n),
            account: AccountId::new(n),
            role,
            character,
            save_floor,
            channel: CHANNEL,
            region: Region::English,
        });
    }

    /// Session `n` sends `lines`.
    pub fn send(&mut self, n: u64, lines: &[&str]) {
        let batch = self.queues.0.entry(SessionId::new(n)).or_default();
        for line in lines {
            batch.push(line);
        }
        self.handle(Inbound::Packets {
            session: SessionId::new(n),
        });
    }

    pub fn exit(&mut self, n: u64) {
        self.handle(Inbound::Exit {
            session: SessionId::new(n),
        });
    }

    pub fn command(&mut self, name: &str, args: &str, caller: CommandCaller) -> Result<String, CommandError> {
        self.handle(Inbound::Command {
            id: CommandId(1),
            name: name.into(),
            args: args.into(),
            caller,
        });
        self.outbound
            .iter()
            .rev()
            .find_map(|message| match message {
                Outbound::Reply { result, .. } => Some(result.clone()),
                _ => None,
            })
            .unwrap()
    }

    /// Moves the clock to `ms` and runs what is due.
    pub fn advance_to(&mut self, ms: u64) {
        self.now = GameTime::from_millis(ms);
        self.shard.run_due_timers(self.now);
        self.shard.tick_active_maps(self.now);
        self.finish_step();
    }

    /// Commits `content` (as the host does: its diff from the version the shard runs on) and runs one step of its
    /// reconcile work.
    pub fn commit(&mut self, content: &Content) {
        let commit = self.prepare(content);
        self.handle(Inbound::Commit(commit));
    }

    /// The commit of `content` as the host prepares it: the files that differ from the version the shard runs on,
    /// prepared against it (the next version number, the diff).
    pub fn prepare(&self, content: &Content) -> shard::Commit {
        let current = self.shard.content();
        let changes = content::ChangeSet::between(current.source(), content.source());
        let (content, diff, _) = content::prepare(current, changes).unwrap().into_parts();
        shard::Commit {
            content: Arc::new(content),
            diff: Arc::new(diff),
        }
    }

    pub fn finish_step(&mut self) {
        self.shard.run_reconciles(self.now);
        let received = &mut self.received;
        self.shard.flush_output(&mut |flushed| {
            let mut decoder = ChannelDecoder::from_server(1 << 20);
            decoder.feed(flushed.bytes).unwrap();
            let lines = received.entry(flushed.session.get()).or_default();
            while let Some(packet) = decoder.next_packet().unwrap() {
                let mut text = String::new();
                proto::Codepage::Windows1252.decode_into(packet, &mut text);
                lines.push(text);
            }
        });
        for message in self.shard.drain_outbound() {
            match message {
                Outbound::Realm { request } => self.realm.push(request),
                other => self.outbound.push(other),
            }
        }
    }

    /// The requests to the realm since the last call.
    pub fn take_realm(&mut self) -> Vec<game_api::realm::RealmRequest> {
        core::mem::take(&mut self.realm)
    }

    /// What session `n` received since the last call.
    pub fn take(&mut self, n: u64) -> Vec<String> {
        self.received.remove(&n).unwrap_or_default()
    }

    /// The outbound messages since the last call.
    pub fn take_outbound(&mut self) -> Vec<Outbound> {
        core::mem::take(&mut self.outbound)
    }

    /// Where character `n` stands.
    pub fn location(&self, n: u64) -> Option<(MapId, CellPos)> {
        let world = self.shard.world();
        let player = world.player_by_character(CharacterId::new(n))?;
        world.player(player)?.location().map(|l| (l.map, l.cell))
    }
}

/// Owned lines, for comparisons.
pub fn lines(lines: &[&str]) -> Vec<String> {
    lines.iter().map(|&line| line.to_owned()).collect()
}
