//! [`Ctx`]: what a handler sees while it runs.

use crate::PacketError;
use crate::command::SettledAnswer;
use crate::event::Event;
use crate::pin::{PinKey, Pins};
use crate::reconcile::EngineReads;
use crate::registry::{ENGINE, ItemUseCall, ItemUseKey, NpcRunCall, Registry};
use crate::request::Request;
use crate::timer::{Scheduled, SystemTimer, TimerEdits};
use content::{CellPos, Content, Declared, DialogDef, MapAttributesRef, PinnedView, ReadLog, ReadsNow, View, parts};
use core::any::TypeId;
use core::fmt;
use ids::{MapId, MonsterVnum, SpawnId};
use proto::Packet;
use std::collections::VecDeque;
use std::sync::Arc;
use world::path::{self, Search};
use world::{
    Attacker, Audience, Entity, EntityKinds, ForcedOutcome, GameTime, GoldRefused, GroundItem, GroundKey,
    MapInstanceId, Mate, MateKey, Monster, MonsterKey, MonsterSheet, NewGroundItem, NewMate, NewMonster, NewNpc, Npc,
    NpcKey, Player, PlayerKey, Respawn, Rng, TimerKey, Timers, World, WorldError,
};

/// What a handler sees while it runs: the time of the step, the content version through the parts its system declared
/// ([`Ctx::view`]), the shard's world and generator, and the ways to act on what is not its own (packets, events,
/// requests to the engine, timers, pins).
///
/// Everything a handler does goes through it, so a run is a function of the shard's messages, its time and its seed
/// (`AGENTS.md` §1.6). The engine builds one per dispatch ([`Ctx::new`]); systems never build one.
///
/// **Systems ask, the engine does** (`docs/spec/world/runtime.md` §4). A handler reads the whole world but changes
/// only what is its to change: a player's row ([`Ctx::player_mut`]), its cell on its map ([`Ctx::move_player`]),
/// output, events and its own timers. Putting players in or out of the world or a map, map instances and the flush
/// are the engine's ([`Ctx::request`]); a handler never reaches them.
///
/// Its debug text names the system, the time and the versions, never what they hold: content is read through a view.
pub struct Ctx<'s> {
    system: &'static str,
    now: GameTime,
    content: &'s Arc<Content>,
    previous: Option<&'s Content>,
    reader: Option<TypeId>,
    read_log: Option<&'s ReadLog>,
    world: &'s mut World,
    rng: &'s mut Rng,
    timers: &'s mut Timers<Scheduled>,
    edits: &'s mut TimerEdits,
    pins: &'s mut Pins,
    queue: &'s mut Queue,
    text: &'s mut String,
    settled: &'s mut Option<SettledAnswer>,
    listing: Option<MapInstanceId>,
    registry: &'s Registry,
}

impl fmt::Debug for Ctx<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Ctx")
            .field("system", &self.system)
            .field("now", &self.now)
            .field("version", &self.content.version())
            .field("previous", &self.previous.map(Content::version))
            .finish_non_exhaustive()
    }
}

/// The parts the engine lends a [`Ctx`].
#[derive(Debug)]
pub struct CtxParts<'s> {
    /// The system whose code runs (the timers it schedules carry it).
    pub system: &'static str,
    /// The time of the step.
    pub now: GameTime,
    /// The content version of the step.
    pub content: &'s Arc<Content>,
    /// The version before the last commit, while a reconciler of that commit runs ([`Ctx::previous_view`]).
    pub previous: Option<&'s Content>,
    /// The type the system declared its reads with (`Registry::reader`): the only one [`Ctx::view`] accepts.
    pub reader: Option<TypeId>,
    /// Where views note their reads, when the shard has a log attached (the probe).
    pub read_log: Option<&'s ReadLog>,
    /// The shard's world.
    pub world: &'s mut World,
    /// The shard's generator.
    pub rng: &'s mut Rng,
    /// The systems' timers.
    pub timers: &'s mut Timers<Scheduled>,
    /// Where the call's timer changes wait for the engine's verdict on the call.
    pub edits: &'s mut TimerEdits,
    /// The shard's pins.
    pub pins: &'s mut Pins,
    /// Where events and requests wait for the engine.
    pub queue: &'s mut Queue,
    /// Scratch space for a packet's text, kept by the engine so that writing a packet allocates nothing once warm.
    pub text: &'s mut String,
    /// Where a command's handler leaves the function that finishes its answer ([`Ctx::answer_when_settled`]); the
    /// engine reads it after a command only.
    pub settled: &'s mut Option<SettledAnswer>,
    /// The instance whose shared entity listing a redraw sends once ([`Ctx::send_listing`]); none otherwise.
    pub listing: Option<MapInstanceId>,
    /// The registry, for the second level of dispatch ([`Ctx::dispatch_npc_run`], [`Ctx::dispatch_guri`],
    /// [`Ctx::dispatch_item_use`]).
    pub registry: &'s Registry,
}

/// Why [`Ctx::move_player`] did not move a player.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MoveError {
    /// No such player (it left, or the key is stale).
    NoPlayer,
    /// The player stands on no map (between two maps).
    NotPlaced,
    /// The cell is not walkable on the player's map (blocked, or outside the grid).
    Blocked,
}

impl fmt::Display for MoveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NoPlayer => "no such player",
            Self::NotPlaced => "the player stands on no map",
            Self::Blocked => "the cell is not walkable",
        })
    }
}

impl std::error::Error for MoveError {}

/// Why a monster, NPC or ground item was not put on a map or moved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntityError {
    /// No such map instance (it was dropped, or the key is stale).
    NoInstance,
    /// No such monster, NPC or item (it is gone, or the key is stale).
    NoEntity,
    /// The cell is not walkable on the instance's map (blocked, or outside the grid).
    Blocked,
    /// The instance gave its last client ID: it takes no further monster, NPC or ground item
    /// (`docs/spec/monsters/entities.md` §1; the shard reports it for the host to log).
    NoClientId,
}

/// The world's refusal of a spawn as a system sees it.
const fn entity_error(error: WorldError) -> EntityError {
    match error {
        WorldError::ClientIdsExhausted(_) => EntityError::NoClientId,
        _ => EntityError::NoInstance,
    }
}

impl fmt::Display for EntityError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NoInstance => "no such map instance",
            Self::NoEntity => "no such entity",
            Self::Blocked => "the cell is not walkable",
            Self::NoClientId => "the map instance has no client ID left",
        })
    }
}

impl std::error::Error for EntityError {}

/// Why an NPC is not at hand for a request ([`Ctx::npc_at_hand`], D132). Each is a request the client should not have
/// sent (or sent from too far): nothing is answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NpcRefused {
    /// The player is not on a map.
    NotHere,
    /// The player is dead.
    Dead,
    /// No such NPC on the player's map instance.
    NoNpc,
    /// The NPC is farther than the reach.
    OutOfReach,
}

impl fmt::Display for NpcRefused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NotHere => "the player is on no map",
            Self::Dead => "the player is dead",
            Self::NoNpc => "no such NPC on the player's map",
            Self::OutOfReach => "the NPC is out of reach",
        })
    }
}

impl std::error::Error for NpcRefused {}

/// Why [`Ctx::durable`] refused an action: the answer of an earlier durable action is still held (its save is not
/// stored yet, or failed and is sent again). The caller answers with its "busy" message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Busy;

impl fmt::Display for Busy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("an earlier answer waits for its save")
    }
}

impl std::error::Error for Busy {}

/// Where a durable action writes its answer ([`Ctx::hold`]): the player's held answer, released to its client once
/// the save that holds the outcome is stored (D141).
#[derive(Debug)]
pub struct Hold<'c, 's> {
    ctx: &'c mut Ctx<'s>,
    player: PlayerKey,
}

impl Hold<'_, '_> {
    /// Holds a packet.
    pub fn send<'p, P: Packet<'p>>(&mut self, packet: &P) {
        self.ctx.text.clear();
        proto::encode_into(packet, self.ctx.text);
        self.ctx.world.hold(self.player, self.ctx.text);
    }

    /// Holds a packet given as text.
    pub fn send_text(&mut self, text: &str) {
        self.ctx.world.hold(self.player, text);
    }
}

impl<'s> Ctx<'s> {
    /// The context of one dispatch. For the engine.
    #[must_use]
    pub fn new(parts: CtxParts<'s>) -> Self {
        let CtxParts {
            system,
            now,
            content,
            previous,
            reader,
            read_log,
            world,
            rng,
            timers,
            edits,
            pins,
            queue,
            text,
            settled,
            listing,
            registry,
        } = parts;
        Self {
            system,
            now,
            content,
            previous,
            reader,
            read_log,
            world,
            rng,
            timers,
            edits,
            pins,
            queue,
            text,
            settled,
            listing,
            registry,
        }
    }

    /// Has the engine finish this command's answer once it ran what the handler asked (its requests, and the events
    /// they raised): `finish` gets the handler's answer and reads the world then, so a command that asks for a map
    /// change answers where the player ended up (a fault while it joins moves it to the safe place). Only a command's
    /// handler has an answer to finish: anywhere else it does nothing; a handler that panics finishes nothing.
    pub fn answer_when_settled(&mut self, finish: SettledAnswer) {
        *self.settled = Some(finish);
    }

    /// The time of the step.
    #[must_use]
    pub const fn now(&self) -> GameTime {
        self.now
    }

    /// The content version of the step, seen through the parts the system declared: `R` is the type its crate made
    /// with `content::declare_reads!` and registered ([`crate::Registrar::reads`]). Read definitions here every time
    /// (live state keeps their IDs only). The view borrows the version, not the context.
    ///
    /// # Panics
    /// When `R` is not the declaration the running system registered: a view of another type would widen its reads.
    /// The panic is contained as any fault of the system's code (`docs/spec/content/reload.md` §3).
    #[must_use]
    pub fn view<R: Declared>(&self) -> View<'s, R> {
        self.check_reader::<R>();
        match self.read_log {
            Some(log) => View::noted(self.content, log, self.system),
            None => View::new(self.content),
        }
    }

    /// The version before the last commit, seen through the system's declaration, while a reconciler of that commit
    /// runs: what the reconciler compares with [`Ctx::view`] to know what changed for the state it keeps. `None`
    /// anywhere else. Its reads are not noted: they repair live state, they do not use the old version.
    ///
    /// # Panics
    /// As [`Ctx::view`].
    #[must_use]
    pub fn previous_view<R: Declared>(&self) -> Option<View<'s, R>> {
        self.check_reader::<R>();
        self.previous.map(View::new)
    }

    /// Pins the step's version for the running system: live state keeps the [`PinKey`] and reads the version through
    /// [`Ctx::view_pinned`] until [`Ctx::unpin`]. A commit never waits for a pin; `content.status` lists every pin
    /// with its system and age. If the handler panics, the pin is let go.
    pub fn pin(&mut self) -> PinKey {
        self.pins.pin(self.content, self.system, self.now)
    }

    /// Lets go of a pin the running system made; whether it held one under `key`. If the handler panics, the pin
    /// stays.
    pub fn unpin(&mut self, key: PinKey) -> bool {
        self.pins.unpin(key, self.system)
    }

    /// The version pinned under `key`, seen through the parts the system declared `Pin`; `None` when the key is not a
    /// pin of the running system.
    ///
    /// # Panics
    /// As [`Ctx::view`].
    #[must_use]
    pub fn view_pinned<R: Declared>(&self, key: PinKey) -> Option<PinnedView<'_, R>> {
        self.check_reader::<R>();
        let pin = self.pins.get(key).filter(|pin| pin.system() == self.system)?;
        Some(match self.read_log {
            Some(log) => PinnedView::noted(pin.content(), log, self.system),
            None => PinnedView::new(pin.content()),
        })
    }

    /// Panics unless `R` is the running system's registered declaration.
    fn check_reader<R: Declared>(&self) {
        if self.reader != Some(TypeId::of::<R>()) {
            panic!(
                "system `{}` asked for a view through `{}`, which is not the declaration it registered",
                self.system,
                core::any::type_name::<R>()
            );
        }
    }

    /// The engine's own view, for what it does on a system's behalf (the walkable check of [`Ctx::move_player`]).
    fn engine_view(&self) -> View<'s, EngineReads> {
        match self.read_log {
            Some(log) => View::noted(self.content, log, ENGINE),
            None => View::new(self.content),
        }
    }

    /// The wall-clock time now (microseconds since the Unix epoch), from the shard's configured start and its game time
    /// ([`World::wall_time`]): what a stored wall-clock time (a mute's end) is compared with.
    #[must_use]
    pub const fn wall_now(&self) -> world::items::WallTime {
        self.world.wall_time(self.now)
    }

    /// Whether `player` is muted now ([`world::Social::is_muted`]): every player-authored chat channel checks it (D160).
    #[must_use]
    pub fn is_muted(&self, player: PlayerKey) -> bool {
        let now = self.wall_now();
        self.world
            .player(player)
            .is_some_and(|p| p.progress().social().is_muted(now))
    }

    /// The shard's world, to read. It changes through the other methods: see the type's documentation.
    #[must_use]
    pub fn world(&self) -> &World {
        self.world
    }

    /// The shard's seeded generator: the only source of randomness.
    pub fn rng(&mut self) -> &mut Rng {
        self.rng
    }

    /// The number of a new item of `vnum`, from the shard's block of item numbers (D66, `docs/spec/items/instances.md`
    /// §5). Refused while a content change that removes `vnum` is being committed ([`NoItemId::Removing`],
    /// `docs/spec/content/reload.md` §2), and when the shard has none left ([`NoItemId::Exhausted`]: before the host's
    /// first block arrives, or when items are made faster than blocks come): the rule that makes the item refuses
    /// then. A number taken is never given again, used or not.
    ///
    /// # Errors
    /// [`NoItemId`].
    ///
    /// [`NoItemId`]: world::items::NoItemId
    /// [`NoItemId::Removing`]: world::items::NoItemId::Removing
    /// [`NoItemId::Exhausted`]: world::items::NoItemId::Exhausted
    pub fn new_item_id(&mut self, vnum: ids::ItemVnum) -> Result<ids::ItemInstanceId, world::items::NoItemId> {
        self.world.new_item_id(vnum)
    }

    /// Checks that `player` may start a durable action (D141, `docs/spec/economy/durability.md`): refused while the
    /// answer of an earlier one is held (its save not stored yet, or failed and sent again). A durable action calls it
    /// with its other checks, before it spends anything, then writes its answer through [`Ctx::hold`]. A player that
    /// is not in the world is not busy (the caller's own lookup refuses it).
    ///
    /// # Errors
    /// [`Busy`].
    pub fn durable(&self, player: PlayerKey) -> Result<(), Busy> {
        if self.busy(player) { Err(Busy) } else { Ok(()) }
    }

    /// Whether `player` waits for the answer of a durable action (D141): the economy's write-behind actions (shops,
    /// crafting) refuse while it does, as durable ones do.
    #[must_use]
    pub fn busy(&self, player: PlayerKey) -> bool {
        self.world.player(player).is_some_and(Player::is_holding)
    }

    /// The answer of a durable action, held instead of sent (D141): what is written here reaches `player`'s client
    /// only once the engine stored the save it sends at the end of this step, which holds every change the action
    /// made. Never sent to another session; dropped if the player leaves first (its final save carries the outcome,
    /// and the next entry shows it). Packets sent before the first held one (a refusal) go out at once; from it to the
    /// end of the message, every packet to `player` (its events' packets from other systems included) is held too,
    /// while others get their copies of a broadcast at once (council P7B U2).
    pub fn hold(&mut self, player: PlayerKey) -> Hold<'_, 's> {
        Hold { ctx: self, player }
    }

    /// Changes `player`'s gold by `delta` through the one gold path (D140, [`Player::change_gold`]): against the
    /// content's limit (`world.toml` `[economy] max_gold`), logged as a gold event of `source` (`pickup`, `command
    /// player.gold by 7`, `npc shop 3 buy`, ...) with `detail` (a JSON object's text) at the step's time, the progress
    /// marked for the next save. Returns the gold after it.
    ///
    /// # Errors
    /// [`GoldRefused`]: nothing changed; the caller decides what a refusal means (a sale refused, coins left on the
    /// ground). `GoldRefused::BelowZero` also when the player is not in the world.
    pub fn change_gold(
        &mut self,
        player: PlayerKey,
        delta: i64,
        source: &str,
        detail: Option<&str>,
    ) -> Result<u64, GoldRefused> {
        let limit = self.gold_limit();
        let now = self.now;
        self.world
            .player_mut(player)
            .ok_or(GoldRefused::BelowZero)?
            .change_gold(delta, limit, now, source, detail)
    }

    /// The most gold a character carries (`world.toml` `[economy] max_gold`), read through the engine's declaration
    /// (`WorldSettings`, `ReadAtUse`): a reload changes it for the next change of gold.
    #[must_use]
    pub fn gold_limit(&self) -> u64 {
        self.engine_view().world().economy().max_gold
    }

    /// The outcome forced for `player`'s attempt now (`upgrade.force`, D143), taken from its queue; `None` when the
    /// attempt draws from the generator.
    pub fn take_forced(&mut self, player: PlayerKey) -> Option<ForcedOutcome> {
        self.world.player_mut(player)?.take_forced()
    }

    /// Whether an `n_run` kind is registered, and if so whether it comes from an NPC's dialog
    /// ([`crate::NpcRun::needs_npc`]).
    #[must_use]
    pub fn npc_run_needs_npc(&self, kind: u16) -> Option<bool> {
        self.registry.npc_run(kind).map(|run| run.function.needs_npc)
    }

    /// Runs the handler registered for `call.kind` ([`crate::Registrar::npc_run`]) as its own system: its views,
    /// timers and pins are that system's. `None` when no system handles the kind. For the npcs system, after its
    /// checks.
    pub fn dispatch_npc_run(&mut self, player: PlayerKey, call: NpcRunCall) -> Option<Result<(), PacketError>> {
        let run = self.registry.npc_run(call.kind)?;
        Some(self.as_system(run.system, |ctx| (run.function.handler)(ctx, player, call)))
    }

    /// Runs the handler registered for `guri <kind>` ([`crate::Registrar::guri`]) with the line, as its own system.
    /// `None` when no system handles the kind. For presence, which owns the header.
    pub fn dispatch_guri(&mut self, kind: u16, player: PlayerKey, line: &str) -> Option<Result<(), PacketError>> {
        let guri = self.registry.guri(kind)?;
        Some(self.as_system(guri.system, |ctx| (guri.function)(ctx, player, line)))
    }

    /// Runs the handler registered for a realm answer's kind ([`crate::Registrar::realm_answer`]) as its own system;
    /// whether one is registered. For the engine.
    pub fn dispatch_realm_answer(&mut self, answer: &realm::RealmAnswer) -> bool {
        let Some(handler) = self.registry.realm_answer(answer.kind()) else {
            return false;
        };
        self.as_system(handler.system, |ctx| (handler.function)(ctx, answer));
        true
    }

    /// Runs the handler registered for the use of an item of `key` ([`crate::Registrar::item_use`]), as its own
    /// system. `None` when no system handles it. For the inventory system, which owns `u_i`.
    pub fn dispatch_item_use(
        &mut self,
        key: ItemUseKey,
        player: PlayerKey,
        call: ItemUseCall<'_>,
    ) -> Option<Result<crate::registry::ItemUsed, PacketError>> {
        let handler = self.registry.item_use(key.kind, key.effect)?;
        Some(self.as_system(handler.system, |ctx| (handler.function)(ctx, player, call)))
    }

    /// Writes `item`'s information packet into `out` through the system that writes them
    /// ([`crate::Registrar::item_info`]), as that system; whether the item has one (none without a writer).
    pub fn item_info_text(&mut self, item: &world::items::ItemInstance, out: &mut String) -> bool {
        let Some(writer) = self.registry.item_info() else {
            return false;
        };
        self.as_system(writer.system, |ctx| (writer.function)(ctx, item, out))
    }

    /// Runs `f` as `system`: [`Ctx::view`] accepts that system's declaration, and its timers and pins carry its name.
    /// A panic in `f` is the dispatching call's fault (its scope), as any panic of the code it runs.
    fn as_system<T>(&mut self, system: &'static str, f: impl FnOnce(&mut Self) -> T) -> T {
        let saved = (self.system, self.reader);
        self.system = system;
        self.reader = self.registry.reader(system);
        let out = f(self);
        (self.system, self.reader) = saved;
        out
    }

    /// The NPC `player` names by its client ID, at hand (D132, `docs/spec/npcs/dialogs.md`): the player in the world,
    /// alive, on a map, and the NPC on the same instance within reach (`world.toml` `[economy] npc_reach`, the octile
    /// distance truncated). Checked at every request that names an NPC: moving away closes nothing on the client.
    ///
    /// # Errors
    /// [`NpcRefused`].
    pub fn npc_at_hand(&self, player: PlayerKey, npc: i64) -> Result<NpcKey, NpcRefused> {
        let p = self.world.player(player).ok_or(NpcRefused::NotHere)?;
        let at = p.location().ok_or(NpcRefused::NotHere)?;
        if p.hp == 0 {
            return Err(NpcRefused::Dead);
        }
        let id = u32::try_from(npc).map_err(|_| NpcRefused::NoNpc)?;
        let Some(Entity::Npc(key)) =
            self.world
                .entity_by_client_id(at.instance, world::EntityKind::Npc, world::ClientId::new(id))
        else {
            return Err(NpcRefused::NoNpc);
        };
        self.npc_in_reach(player, key).map(|()| key)
    }

    /// Whether the NPC `key` is within reach of `player` (as [`Ctx::npc_at_hand`]): for a window kept open, checked
    /// again at each request it allows.
    ///
    /// # Errors
    /// [`NpcRefused`].
    pub fn npc_in_reach(&self, player: PlayerKey, key: NpcKey) -> Result<(), NpcRefused> {
        let p = self.world.player(player).ok_or(NpcRefused::NotHere)?;
        let at = p.location().ok_or(NpcRefused::NotHere)?;
        if p.hp == 0 {
            return Err(NpcRefused::Dead);
        }
        let npc = self
            .world
            .npc(key)
            .filter(|_| key.instance() == at.instance)
            .ok_or(NpcRefused::NoNpc)?;
        let reach = u32::from(self.engine_view().world().economy().npc_reach);
        if rules::position::octile_distance(at.cell, npc.cell()) > reach {
            return Err(NpcRefused::OutOfReach);
        }
        Ok(())
    }

    /// The dialog `npc` shows `player` (D131): its placement's (`spawns/<map>.toml` `dialog`), as `dialogs.toml`
    /// has it; `None` for an NPC without one (placed by hand, or its placement names none or one the content lacks).
    /// The one place the choice is made: Phase 9's quests choose another dialog here.
    #[must_use]
    pub fn npc_dialog(&self, player: PlayerKey, npc: NpcKey) -> Option<&'s DialogDef> {
        let _ = player;
        let view = self.engine_view();
        let spawn = self.world.npc(npc)?.spawn()?;
        let id = view.spawn(spawn)?.1.npc.dialog?;
        view.dialogs().get(id)
    }

    /// Whether `npc` offers `player` the button `n_run <kind> <arg>` (D131): its dialog ([`Ctx::npc_dialog`]) has it,
    /// or its shop's sign (`shops/<map>.toml` `sign`, the client's `shoptype.dat` in `dialogs.toml`) has the service
    /// whose tab sends it ([`content::SERVICE_RUNS`]: the upgrade, jewellery, rarity, sum, specialist and crafting
    /// windows are tabs of the shop window, not dialog buttons; council P7A N1).
    #[must_use]
    pub fn npc_offers_run(&self, player: PlayerKey, npc: NpcKey, kind: i32, arg: i32) -> bool {
        if self
            .npc_dialog(player, npc)
            .is_some_and(|dialog| dialog.offers_run(kind, arg))
        {
            return true;
        }
        let view = self.engine_view();
        let Some(spawn) = self.world.npc(npc).and_then(Npc::spawn) else {
            return false;
        };
        view.shops()
            .get(spawn)
            .and_then(|(_, shop)| view.dialogs().sign(shop.sign))
            .is_some_and(|sign| sign.offers_run(kind, arg))
    }

    /// The dialog number `npc`'s placement names (what `npc_req` answers), whether or not `dialogs.toml` has it.
    #[must_use]
    pub fn npc_dialog_id(&self, player: PlayerKey, npc: NpcKey) -> Option<u32> {
        let _ = player;
        let spawn = self.world.npc(npc)?.spawn()?;
        self.engine_view().spawn(spawn)?.1.npc.dialog
    }

    /// A player.
    #[must_use]
    pub fn player(&self, key: PlayerKey) -> Option<&Player> {
        self.world.player(key)
    }

    /// A player's row, to change the systems' state: its public fields (name, looks, levels, points, speed,
    /// direction, flags, the last walk). Its identity (character, account, session, role, channel, codepage), its
    /// save state and when it last entered a map are the engine's and only readable here: the world indexes the
    /// identity and the engine's sequences keep the rest (`docs/spec/world/runtime.md` §4).
    pub fn player_mut(&mut self, key: PlayerKey) -> Option<&mut Player> {
        self.world.player_mut(key)
    }

    /// Moves a player to another cell of the map it stands on, which marks it for saving. A move to another map is a
    /// [`crate::Request::ChangeMap`].
    ///
    /// # Errors
    /// [`MoveError`] when the player is gone, stands on no map, or the cell is not walkable on its map.
    pub fn move_player(&mut self, key: PlayerKey, cell: CellPos) -> Result<(), MoveError> {
        let at = self
            .world
            .player(key)
            .ok_or(MoveError::NoPlayer)?
            .location()
            .ok_or(MoveError::NotPlaced)?;
        if !self
            .engine_view()
            .grid(at.map)
            .is_some_and(|grid| grid.is_walkable(cell))
        {
            return Err(MoveError::Blocked);
        }
        self.world.move_player(key, cell).map_err(|_| MoveError::NotPlaced)
    }

    /// An entity's running buffs (`docs/spec/combat/buffs.md`): read by every system (the pipeline's overlay and
    /// counts, `st`), changed by the buffs system.
    #[must_use]
    pub fn effects(&self, entity: Entity) -> Option<&world::Effects> {
        self.world.effects(entity)
    }

    /// An entity's running buffs to change, made empty when it has none (the buffs system's).
    pub fn effects_mut(&mut self, entity: Entity) -> Option<&mut world::Effects> {
        self.world.effects_mut(entity)
    }

    /// Takes an entity's running buffs away (the buffs system's).
    pub fn take_effects(&mut self, entity: Entity) -> Option<Box<world::Effects>> {
        self.world.take_effects(entity)
    }

    // Monsters, NPCs and ground items (`docs/spec/monsters/entities.md`): their rows are the systems' to change, their
    // cells change only through the moves here, so the spatial index stays right.

    /// A monster.
    #[must_use]
    pub fn monster(&self, key: MonsterKey) -> Option<&Monster> {
        self.world.monster(key)
    }

    /// A monster, to change (its cell through [`Ctx::move_monster`]).
    pub fn monster_mut(&mut self, key: MonsterKey) -> Option<&mut Monster> {
        self.world.monster_mut(key)
    }

    /// A monster's attackers, in the order first seen (`docs/spec/monsters/ai.md` §3): read-only for every system
    /// (combat reads them for experience and drop ownership); the monsters system keeps them.
    #[must_use]
    pub fn attackers(&self, key: MonsterKey) -> &[Attacker] {
        self.world.attackers(key)
    }

    /// Notes an attacker of a monster now: refreshed when listed, else added (the one seen longest ago dropped when
    /// [`world::ATTACKERS`] are listed). The monsters system's: whom its AI follows.
    ///
    /// # Errors
    /// [`EntityError::NoEntity`] when the monster is gone.
    pub fn note_attacker(&mut self, key: MonsterKey, entity: Entity) -> Result<(), EntityError> {
        self.world
            .note_attacker(key, entity, self.now)
            .map_err(|_| EntityError::NoEntity)
    }

    /// Notes that `entity` dealt a monster `damage` now: its attackers list as [`Ctx::note_attacker`], and the damage
    /// added to what it dealt while listed (the combat system's damage path; experience and drop ownership read it:
    /// `docs/spec/combat/hits.md` §5).
    ///
    /// # Errors
    /// [`EntityError::NoEntity`] when the monster is gone.
    pub fn note_damage(&mut self, key: MonsterKey, entity: Entity, damage: u64) -> Result<(), EntityError> {
        self.world
            .note_damage(key, entity, self.now, damage)
            .map_err(|_| EntityError::NoEntity)
    }

    /// Keeps the attackers of a monster that `keep` accepts (the monsters system's).
    pub fn retain_attackers(&mut self, key: MonsterKey, keep: impl FnMut(&Attacker) -> bool) {
        self.world.retain_attackers(key, keep);
    }

    /// Forgets every attacker of a monster (the monsters system's: its attention ended).
    pub fn forget_attackers(&mut self, key: MonsterKey) {
        self.world.forget_attackers(key);
    }

    /// Puts a monster on a map instance, with the instance's next client ID. Nothing is sent: the caller shows it
    /// (`in 3`).
    ///
    /// # Errors
    /// [`EntityError::NoInstance`]; [`EntityError::Blocked`] when the cell is not walkable on the instance's map.
    /// [`EntityError::NoClientId`] when the instance gave its last client ID.
    pub fn spawn_monster(&mut self, instance: MapInstanceId, new: NewMonster) -> Result<MonsterKey, EntityError> {
        self.check_cell(instance, new.cell)?;
        let key = self
            .world
            .spawn_monster(instance, new, self.now)
            .map_err(entity_error)?;
        // Its HP and MP are a share of this version's maxima.
        if let Some(monster) = self.world.monster_mut(key) {
            monster.maxima_version = self.content.version();
        }
        Ok(key)
    }

    /// Takes a monster off its instance. Nothing is sent: the caller tells the instance (`out 3`).
    pub fn remove_monster(&mut self, key: MonsterKey) -> Option<Monster> {
        self.world.remove_monster(key)
    }

    /// Moves a monster to another cell of its instance.
    ///
    /// # Errors
    /// [`EntityError::NoEntity`], [`EntityError::Blocked`].
    pub fn move_monster(&mut self, key: MonsterKey, cell: CellPos) -> Result<(), EntityError> {
        self.world.monster(key).ok_or(EntityError::NoEntity)?;
        self.check_cell(key.instance(), cell)?;
        self.world.move_monster(key, cell).map_err(|_| EntityError::NoEntity)
    }

    /// An NPC.
    #[must_use]
    pub fn npc(&self, key: NpcKey) -> Option<&Npc> {
        self.world.npc(key)
    }

    /// An NPC, to change (its cell through [`Ctx::move_npc`]).
    pub fn npc_mut(&mut self, key: NpcKey) -> Option<&mut Npc> {
        self.world.npc_mut(key)
    }

    /// Puts an NPC on a map instance, with the instance's next client ID. Nothing is sent.
    ///
    /// # Errors
    /// As [`Ctx::spawn_monster`].
    pub fn spawn_npc(&mut self, instance: MapInstanceId, new: NewNpc) -> Result<NpcKey, EntityError> {
        self.check_cell(instance, new.cell)?;
        let key = self.world.spawn_npc(instance, new).map_err(entity_error)?;
        if let Some(npc) = self.world.npc_mut(key) {
            npc.maxima_version = self.content.version();
        }
        Ok(key)
    }

    /// Takes an NPC off its instance. Nothing is sent.
    pub fn remove_npc(&mut self, key: NpcKey) -> Option<Npc> {
        self.world.remove_npc(key)
    }

    /// Moves an NPC to another cell of its instance.
    ///
    /// # Errors
    /// [`EntityError::NoEntity`], [`EntityError::Blocked`].
    pub fn move_npc(&mut self, key: NpcKey, cell: CellPos) -> Result<(), EntityError> {
        self.world.npc(key).ok_or(EntityError::NoEntity)?;
        self.check_cell(key.instance(), cell)?;
        self.world.move_npc(key, cell).map_err(|_| EntityError::NoEntity)
    }

    /// A mate.
    #[must_use]
    pub fn mate(&self, key: MateKey) -> Option<&Mate> {
        self.world.mate(key)
    }

    /// A mate, to change (its cell through [`Ctx::move_mate`]; its saved values are its record's:
    /// [`Player::companions_mut`]).
    pub fn mate_mut(&mut self, key: MateKey) -> Option<&mut Mate> {
        self.world.mate_mut(key)
    }

    /// Puts a team member on its owner's map instance, with the instance's next client ID, and links its record to
    /// it. Nothing is sent.
    ///
    /// # Errors
    /// [`EntityError::NoEntity`] when the owner stands on no map, has no such companion, or the companion stands on
    /// a map already; [`EntityError::Blocked`]; [`EntityError::NoClientId`].
    pub fn spawn_mate(&mut self, new: NewMate) -> Result<MateKey, EntityError> {
        let instance = self
            .world
            .player(new.owner)
            .and_then(Player::instance)
            .ok_or(EntityError::NoEntity)?;
        self.check_cell(instance, new.cell)?;
        self.world.spawn_mate(new).map_err(|error| match error {
            WorldError::ClientIdsExhausted(_) => EntityError::NoClientId,
            _ => EntityError::NoEntity,
        })
    }

    /// Takes a mate off its instance and unlinks its record. Nothing is sent: the caller tells the instance (`out 2`).
    pub fn remove_mate(&mut self, key: MateKey) -> Option<Mate> {
        self.world.remove_mate(key)
    }

    /// Moves a mate to another cell of its instance.
    ///
    /// # Errors
    /// [`EntityError::NoEntity`], [`EntityError::Blocked`].
    pub fn move_mate(&mut self, key: MateKey, cell: CellPos) -> Result<(), EntityError> {
        self.world.mate(key).ok_or(EntityError::NoEntity)?;
        self.check_cell(key.instance(), cell)?;
        self.world.move_mate(key, cell).map_err(|_| EntityError::NoEntity)
    }

    /// Puts an item on the ground of a map instance, with the instance's next client ID. Nothing is sent.
    ///
    /// # Errors
    /// As [`Ctx::spawn_monster`].
    pub fn drop_ground_item(&mut self, instance: MapInstanceId, new: NewGroundItem) -> Result<GroundKey, EntityError> {
        self.check_cell(instance, new.cell)?;
        self.world
            .drop_ground_item(instance, new, self.now)
            .map_err(entity_error)
    }

    /// Takes an item off the ground. Nothing is sent.
    pub fn remove_ground_item(&mut self, key: GroundKey) -> Option<GroundItem> {
        self.world.remove_ground_item(key)
    }

    /// An item on the ground, to change.
    pub fn ground_item_mut(&mut self, key: GroundKey) -> Option<&mut GroundItem> {
        self.world.ground_item_mut(key)
    }

    /// Every entity of a kind of `kinds` on `instance` within `radius` cells of `cell` on both axes, appended to `out`
    /// in a fixed order (`World::within`, D84).
    pub fn within(
        &self,
        instance: MapInstanceId,
        cell: CellPos,
        radius: u16,
        kinds: EntityKinds,
        out: &mut Vec<Entity>,
    ) {
        self.world.within(instance, cell, radius, kinds, out);
    }

    /// [`Ctx::within`] without a buffer: `found` gets each entity and its cell, in the same order. Allocates nothing.
    pub fn for_each_within(
        &self,
        instance: MapInstanceId,
        cell: CellPos,
        radius: u16,
        kinds: EntityKinds,
        found: impl FnMut(Entity, CellPos),
    ) {
        self.world.for_each_within(instance, cell, radius, kinds, found);
    }

    /// A path from `from` to `to` on the grid of `instance`'s map, within the shard's searches of this tick (D86:
    /// [`world::path::SEARCHES_PER_TICK`]; refused ones answer [`Search::Deferred`]). `R` declares `MapGrid`.
    /// [`Search::NotFound`] when the instance or its grid is gone.
    ///
    /// # Panics
    /// As [`Ctx::view`].
    pub fn search_path<R>(&mut self, instance: MapInstanceId, from: CellPos, to: CellPos) -> Search
    where
        R: Declared + ReadsNow<parts::MapGrid>,
    {
        let Some(map) = self.world.instance(instance).map(world::MapInstance::map) else {
            return Search::NotFound;
        };
        let Some(grid) = self.view::<R>().grid(map) else {
            return Search::NotFound;
        };
        self.world.search_path(grid, self.now, from, to)
    }

    /// Whether a walker can go from `from` to `to` on the grid of `map` by a way costing at most `max_cost` (10 a
    /// straight step, 14 a diagonal): the walk check's wall test (`docs/spec/world/movement.md` §2.8,
    /// [`world::path::PathFinder::walkable_within`]). Not counted in the tick's searches: one per walk, bounded by its
    /// length. `R` declares `MapGrid`. [`path::Reach::Unreachable`] when the map has no grid.
    ///
    /// # Panics
    /// As [`Ctx::view`].
    pub fn walkable_within<R>(&mut self, map: MapId, from: CellPos, to: CellPos, max_cost: u32) -> path::Reach
    where
        R: Declared + ReadsNow<parts::MapGrid>,
    {
        let Some(grid) = self.view::<R>().grid(map) else {
            return path::Reach::Unreachable;
        };
        self.world.walkable_within(grid, from, to, max_cost)
    }

    /// Lists a placement's respawn on `instance`, due at `due` (the monsters system's map tick takes it, D82).
    ///
    /// # Errors
    /// [`EntityError::NoInstance`].
    pub fn schedule_respawn(
        &mut self,
        instance: MapInstanceId,
        due: GameTime,
        spawn: SpawnId,
    ) -> Result<(), EntityError> {
        self.world
            .schedule_respawn(instance, due, spawn)
            .map_err(|_| EntityError::NoInstance)
    }

    /// Lists again a respawn that could not come back now (no walkable cell for it, no sheet), due at `due`, and
    /// counts it (`World::respawn_retries`): the placement keeps a respawn due (`docs/spec/monsters/entities.md` §5).
    ///
    /// # Errors
    /// [`EntityError::NoInstance`].
    pub fn retry_respawn(&mut self, instance: MapInstanceId, due: GameTime, spawn: SpawnId) -> Result<(), EntityError> {
        self.world
            .retry_respawn(instance, due, spawn)
            .map_err(|_| EntityError::NoInstance)
    }

    /// The earliest respawn of `instance` due now, taken off its list.
    pub fn take_due_respawn(&mut self, instance: MapInstanceId) -> Option<Respawn> {
        self.world.take_due_respawn(instance, self.now)
    }

    /// Takes every respawn of `spawn` off `instance`'s list; how many.
    pub fn cancel_respawn(&mut self, instance: MapInstanceId, spawn: SpawnId) -> usize {
        self.world.cancel_respawn(instance, spawn)
    }

    /// The shared sheet of a monster kind on the step's version (D88): built from its definition at its first use on
    /// the version, through the system's view (`R` declares `Monsters`, checked and noted as any read). `None` when
    /// the version has no such monster.
    ///
    /// # Panics
    /// As [`Ctx::view`].
    pub fn monster_sheet<R>(&mut self, vnum: MonsterVnum) -> Option<&MonsterSheet>
    where
        R: Declared + ReadsNow<parts::Monsters>,
    {
        let def = self.view::<R>().monster(vnum)?;
        Some(
            self.world
                .monster_sheets_mut()
                .get_or_build(def, self.content.version()),
        )
    }

    /// Rebuilds a mate's stat sheet from the step's version through the system's view (task 6.5, D119,
    /// [`World::rebuild_mate_sheet`]): its monster at its record's level, a partner's gear and card, its buffs. `R`
    /// declares the companion tables, the monsters and the item parts a companion's sheet reads
    /// ([`world::MateContent`]). Whether it was built: not for a mate that is gone or whose monster the version lacks
    /// (inert, D67). Sends nothing.
    ///
    /// # Panics
    /// As [`Ctx::view`].
    pub fn rebuild_mate_sheet<R>(&mut self, key: MateKey) -> bool
    where
        R: Declared
            + ReadsNow<parts::Monsters>
            + ReadsNow<parts::CompanionRules>
            + ReadsNow<parts::ItemStats>
            + ReadsNow<parts::Shells>
            + ReadsNow<parts::Runes>,
    {
        let view = self.view::<R>();
        let Some(vnum) = self.world.mate_record(key).map(|(_, record)| record.vnum) else {
            return false;
        };
        let Some(def) = view.monster(vnum) else {
            return false;
        };
        self.world
            .rebuild_mate_sheet(key, def, view.companions(), &world::MateContent(view))
    }

    /// Whether `cell` is walkable on `instance`'s map.
    fn check_cell(&self, instance: MapInstanceId, cell: CellPos) -> Result<(), EntityError> {
        let map = self.world.instance(instance).ok_or(EntityError::NoInstance)?.map();
        if self.engine_view().grid(map).is_some_and(|grid| grid.is_walkable(cell)) {
            Ok(())
        } else {
            Err(EntityError::Blocked)
        }
    }

    /// The instance linked to `instance` (`World::linked_instance`): whose players hear `instance`'s. The link is a
    /// map's attribute, read through the system's view (`R` declares `MapAttributes`, checked and noted as any read),
    /// but while a commit's link reconcile waits the engine holds the link the clients still draw
    /// (`docs/spec/content/reload.md` §5).
    ///
    /// # Panics
    /// As [`Ctx::view`].
    #[must_use]
    pub fn linked_instance<R>(&self, instance: MapInstanceId) -> Option<MapInstanceId>
    where
        R: Declared + ReadsNow<parts::MapAttributes>,
    {
        let view = self.view::<R>();
        self.world
            .linked_instance_by(instance, |map| view.map(map).and_then(MapAttributesRef::linked))
    }

    /// Sends a packet to one player. While the player's answer is held ([`Ctx::hold`]), it waits behind it, in order
    /// (PR #19 B4).
    pub fn send<'p, P: Packet<'p>>(&mut self, to: PlayerKey, packet: &P) {
        self.text.clear();
        proto::encode_into(packet, self.text);
        self.world.send(to, self.text);
    }

    /// Sends one packet to each of `to`, written once (plan §11: a broadcast encoded once), each copy behind its
    /// player's held answer as [`Ctx::send`] would put it.
    pub fn send_each<'p, P: Packet<'p>>(&mut self, to: &[PlayerKey], packet: &P) {
        if to.is_empty() {
            return;
        }
        self.text.clear();
        proto::encode_into(packet, self.text);
        for &player in to {
            self.world.send(player, self.text);
        }
    }

    /// Sends a packet to one player at once, never behind its held answer: a refusal, which changes nothing the
    /// answer shows (above all the refusal of a busy player, which is about the wait itself).
    pub fn send_now<'p, P: Packet<'p>>(&mut self, to: PlayerKey, packet: &P) {
        self.text.clear();
        proto::encode_into(packet, self.text);
        self.world.send_now(to, self.text);
    }

    /// Sends a packet of a shared entity listing (a map join slot of [`crate::MapJoinSlot::is_shared`]) to `joiner`: at a
    /// player's map join, to that player; while the engine redraws an instance's entities, to the whole instance at
    /// once, so the packet is written once rather than once per player (`docs/spec/monsters/entities.md` §6).
    pub fn send_listing<'p, P: Packet<'p>>(&mut self, joiner: PlayerKey, packet: &P) {
        match self.listing {
            Some(instance) => self.broadcast(Audience::Instance(instance), packet),
            None => self.send(joiner, packet),
        }
    }

    /// [`Ctx::send_listing`] of a packet given as text.
    pub fn send_listing_text(&mut self, joiner: PlayerKey, text: &str) {
        match self.listing {
            Some(instance) => self.broadcast_text(Audience::Instance(instance), text),
            None => self.send_text(joiner, text),
        }
    }

    /// Sends a packet to an audience, written and packed once per codepage present in it.
    pub fn broadcast<'p, P: Packet<'p>>(&mut self, audience: Audience, packet: &P) {
        self.text.clear();
        proto::encode_into(packet, self.text);
        self.world.broadcast(self.content, audience, self.text);
    }

    /// Sends a packet that borrows from the world (a player's name, ...) to one player: `build` reads the world and
    /// writes at most one packet into the [`Outgoing`] it is given; nothing is sent when it writes none. No copy of
    /// what the packet borrows is made.
    pub fn send_with(&mut self, to: PlayerKey, build: impl FnOnce(&World, &mut Outgoing<'_>)) {
        self.text.clear();
        build(self.world, &mut Outgoing { text: self.text });
        if !self.text.is_empty() {
            self.world.send(to, self.text);
        }
    }

    /// Sends a packet that borrows from the world to an audience ([`Ctx::send_with`], [`Ctx::broadcast`]).
    pub fn broadcast_with(&mut self, audience: Audience, build: impl FnOnce(&World, &mut Outgoing<'_>)) {
        self.text.clear();
        build(self.world, &mut Outgoing { text: self.text });
        if !self.text.is_empty() {
            self.world.broadcast(self.content, audience, self.text);
        }
    }

    /// Sends a packet given as text to one player (for tests and replays; systems send typed packets).
    pub fn send_text(&mut self, to: PlayerKey, text: &str) {
        self.world.send(to, text);
    }

    /// Sends a packet given as text to one player at once ([`Ctx::send_now`]).
    pub fn send_text_now(&mut self, to: PlayerKey, text: &str) {
        self.world.send_now(to, text);
    }

    /// Sends a packet given as text to an audience.
    pub fn broadcast_text(&mut self, audience: Audience, text: &str) {
        self.world.broadcast(self.content, audience, text);
    }

    /// Emits an event: its subscribers run after the current handler returns.
    pub fn emit(&mut self, event: Event) {
        self.queue.events.push_back(event);
    }

    /// Asks the engine for something only it does (a map change, a save, a disconnect, a channel move); it runs after
    /// the current handler returns, in the order requested.
    pub fn request(&mut self, request: Request) {
        self.queue.requests.push_back(request);
    }

    /// Sends a request to the realm (D154): carried to the realm's inbox in the order made, after the handler returns;
    /// dropped with everything else the handler did if it panics. The realm's answer comes back as a message of its
    /// own, to the handler registered for its kind ([`crate::Registrar::realm_answer`]).
    pub fn realm(&mut self, request: realm::RealmRequest) {
        self.queue.requests.push_back(Request::Realm(request));
    }

    /// Shows a packet to `audience` on every channel (D154): written once here, as text, and by each shard in its
    /// receivers' codepages. A shout's own copy for the player who acted is held ([`Ctx::hold`]) while everyone else's
    /// goes through the realm ([`realm::RealmAudience::AllExcept`]).
    pub fn realm_broadcast<'p, P: Packet<'p>>(&mut self, audience: realm::RealmAudience, packet: &P) {
        self.text.clear();
        proto::encode_into(packet, self.text);
        let text: Box<str> = self.text.as_str().into();
        self.realm(realm::RealmRequest::Broadcast { audience, text });
    }

    /// Saves two players of the shard in one transaction (D156, a trade's both sides): their answers held now
    /// ([`Ctx::hold`]) are released when it is stored. Until then the host writes every later save of either as a
    /// joint of both, so neither side is ever stored without the other.
    pub fn save_joint(&mut self, a: PlayerKey, b: PlayerKey) {
        self.queue.requests.push_back(Request::SaveJoint { players: [a, b] });
    }

    /// Saves `player` with the realm rows of the operation `op` the realm reserved, in one transaction (D156): its
    /// answer held now ([`Ctx::hold`]) is released when it is stored; the realm makes the operation final then.
    pub fn save_with(&mut self, player: PlayerKey, op: realm::RealmOpId, write: realm::RealmWrite) {
        self.queue.requests.push_back(Request::SaveWith { player, op, write });
    }

    /// Tells the realm's directory that what it keeps of `player` changed (options, mute, family).
    pub fn presence_changed(&mut self, player: PlayerKey) {
        self.queue.requests.push_back(Request::SyncPresence { player });
    }

    /// The shard's social side tables, to change (D157): invitations, groups, the players' social caches.
    pub fn social_mut(&mut self) -> &mut world::social::SocialTables {
        self.world.social_mut()
    }

    /// Sets a game master override on `player` (D175: a speed, size, zoom or god mode, transient, kept across maps,
    /// [`world::GmOverrides`]); the previous override of its kind, if any. Refused for a player not in the world. The
    /// system that owns the override's meaning sends what it changes (the stats system's `cond`, presence's `char_sc`).
    pub fn set_gm_override(
        &mut self,
        player: PlayerKey,
        value: world::GmOverride,
    ) -> Result<Option<world::GmOverride>, world::WorldError> {
        self.world.set_gm_override(player, value)
    }

    /// Clears `player`'s game master override of `kind`; what it was, if set.
    pub fn clear_gm_override(&mut self, player: PlayerKey, kind: world::GmOverrideKind) -> Option<world::GmOverride> {
        self.world.clear_gm_override(player, kind)
    }

    /// Runs `timer` `delay_ms` milliseconds from now, under the name of the system whose handler schedules it. If the
    /// handler panics, the timer is never scheduled.
    pub fn schedule(&mut self, delay_ms: u64, timer: SystemTimer) -> TimerKey {
        let scheduled = Scheduled {
            system: self.system,
            timer,
        };
        let key = self.timers.schedule(self.now.plus_millis(delay_ms), scheduled);
        self.edits.scheduled(key);
        key
    }

    /// Cancels a timer that has not fired; whether it was still scheduled. If the handler panics, the timer stays.
    pub fn cancel(&mut self, key: TimerKey) -> bool {
        self.edits.cancel(self.timers, key)
    }
}

/// Where [`Ctx::send_with`] and [`Ctx::broadcast_with`] take the packet to send: the engine's scratch text.
#[derive(Debug)]
pub struct Outgoing<'t> {
    text: &'t mut String,
}

impl Outgoing<'_> {
    /// Writes the packet to send, replacing one written before.
    pub fn packet<'p, P: Packet<'p>>(&mut self, packet: &P) {
        self.text.clear();
        proto::encode_into(packet, self.text);
    }
}

/// Events and requests waiting for the engine, in the order they were made. The engine owns one and drains it after
/// every handler; it keeps its capacity, so a warm shard allocates nothing here.
#[derive(Debug, Default)]
pub struct Queue {
    events: VecDeque<Event>,
    requests: VecDeque<Request>,
}

impl Queue {
    /// An empty queue.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The next emitted event.
    pub fn pop_event(&mut self) -> Option<Event> {
        self.events.pop_front()
    }

    /// The next request.
    pub fn pop_request(&mut self) -> Option<Request> {
        self.requests.pop_front()
    }

    /// Whether nothing waits.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.events.is_empty() && self.requests.is_empty()
    }

    /// Drops everything waiting.
    pub fn clear(&mut self) {
        self.events.clear();
        self.requests.clear();
    }

    /// Where the queue stands, to drop what one handler adds if it fails ([`Queue::rollback`]).
    #[must_use]
    pub fn mark(&self) -> QueueMark {
        QueueMark {
            events: self.events.len(),
            requests: self.requests.len(),
        }
    }

    /// Drops what was added since `mark` (nothing was taken out in between).
    pub fn rollback(&mut self, mark: QueueMark) {
        self.events.truncate(mark.events);
        self.requests.truncate(mark.requests);
    }
}

/// A position in a [`Queue`] ([`Queue::mark`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QueueMark {
    events: usize,
    requests: usize,
}
