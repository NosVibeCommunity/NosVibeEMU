//! [`Snapshot`]: the state of a shard between two messages, as a recording starts from it, and the shard restored from
//! it (`docs/spec/toolkit/recorder.md`, "The snapshot").
//!
//! It holds what decides the shard's next outputs: the time, the generator, the item numbers it holds, every map
//! instance (map, channel, base or not, warm since when) with its players in arrival order (the order of every
//! broadcast) and its mates, every player in table order with all it carries (its items, tattoos and pending item
//! events too, its companions' records and its team order waiting), the layout of both tables (each value's slot and generation, the free slots in
//! free-list order: the keys of later arrivals, the order of every table walk, and the `instance <slot>#<generation>`
//! of `maps.list`), the engine's timers in firing order (periodic saves, wind-downs), and the pins of the version it
//! runs on with the next pin key. It refuses a shard whose systems have timers pending (a system timer holds a
//! handler, which no file can name; none exist yet), one with reconcile work queued (it holds the version before the
//! commit and the diff, which the file does not), and one with pins of an older version (the file holds one).

use crate::config::ShardConfig;
use crate::shard::{EngineTimer, Shard};
use content::{CellPos, Content};
use game_api::{PinKey, Registry};
use ids::{AccountId, ChannelId, CharacterId, MapId};
use proto::Codepage;
use std::collections::BTreeMap;
use std::sync::Arc;
use world::items::{Inventory, ItemBlock, ItemIds};
use world::{
    Appearance, Attackers, Companion, Companions, Fight, ForcedOutcome, GameTime, GroundItem, HeldAnswer, Levels,
    Lifecycle, MapInstanceId, Mate, Monster, NewPlayer, Npc, Player, PlayerFlags, PlayerKey, PopulationLayout,
    Progress, Respawn, Rng, Role, SaveState, SessionId, SlabKey, SlabLayoutError, TeamDelay, Transformation, Walk,
    WorldError,
};

/// A shard between two messages (see the module documentation).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    /// The shard's time.
    pub now: GameTime,
    /// Its generator ([`Rng::state`]).
    pub rng: [u64; 4],
    /// When active maps tick next, if a system ticks.
    pub next_tick: Option<GameTime>,
    /// Its map instances, in table order.
    pub instances: Vec<InstanceState>,
    /// Its players, in table order.
    pub players: Vec<PlayerState>,
    /// The players table's free slots, in free-list order (the next arrival takes the last).
    pub free_players: Vec<SlabKey>,
    /// The instances table's free slots, in free-list order.
    pub free_instances: Vec<SlabKey>,
    /// The engine's timers, in firing order.
    pub timers: Vec<TimerState>,
    /// The pins, by key (all of the version the shard runs on).
    pub pins: Vec<PinState>,
    /// The key the next pin gets.
    pub next_pin: PinKey,
    /// The item numbers the shard holds, and whether it asked for a block.
    pub item_ids: ItemIds,
    /// The items no new instance may be made of now ([`crate::Inbound::ItemBlock`]), with the latest reload generation
    /// seen.
    pub item_block: ItemBlock,
    /// The current day ([`crate::Inbound::DayChanged`]).
    pub day: u32,
    /// The number of the last joint save the shard sent (format 14: the next one follows it).
    pub next_joint: u64,
    /// The number of the last group the shard formed (format 14: the next one follows it).
    pub next_group: u32,
    /// Pending shard-local invitations with their kinds and expiry game times (format 14).
    pub invitations: Vec<(CharacterId, CharacterId, world::social::InviteKind, GameTime)>,
}

/// A pin of a [`Snapshot`]: of the version the shard runs on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PinState {
    /// Its key.
    pub key: PinKey,
    /// The system that holds it.
    pub system: Box<str>,
    /// When it was made.
    pub since: GameTime,
}

/// A map instance of a [`Snapshot`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstanceState {
    /// Its slot and generation in the instances table.
    pub key: SlabKey,
    /// Its map.
    pub map: MapId,
    /// Its channel.
    pub channel: ChannelId,
    /// Whether it is its map's base instance on the channel (the one players walk into).
    pub base: bool,
    /// When it went warm; `None` when it is active.
    pub warm_since: Option<GameTime>,
    /// Its players, by index in [`Snapshot::players`], in arrival order.
    pub players: Vec<usize>,
    /// Its monsters, NPCs, ground items, their tables' layout, its client ID counter and its respawns.
    pub population: PopulationState,
}

/// What stands on a map instance of a [`Snapshot`] besides its players (format 8).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PopulationState {
    /// The client ID the next entity gets.
    pub next_client_id: u32,
    /// Its monsters with their slots, in table order.
    pub monsters: Vec<(SlabKey, Monster)>,
    /// The monsters table's free slots, in free-list order.
    pub free_monsters: Vec<SlabKey>,
    /// Its NPCs with their slots, in table order.
    pub npcs: Vec<(SlabKey, Npc)>,
    /// The NPCs table's free slots, in free-list order.
    pub free_npcs: Vec<SlabKey>,
    /// Its ground items with their slots, in table order.
    pub ground: Vec<(SlabKey, GroundItem)>,
    /// The ground table's free slots, in free-list order.
    pub free_ground: Vec<SlabKey>,
    /// Its mates with their slots, in table order, without their buffs (in [`PopulationState::mate_effects`]) and
    /// their sheet (derived) (format 12).
    pub mates: Vec<(SlabKey, Mate)>,
    /// The mates table's free slots, in free-list order.
    pub free_mates: Vec<SlabKey>,
    /// The running buffs of each mate that has any, by slot, in table order.
    pub mate_effects: Vec<(SlabKey, Vec<BuffState>)>,
    /// The respawns due, in due order.
    pub respawns: Vec<Respawn>,
    /// The attackers of each monster that remembers any, by slot, in table order (`ai.md` §3).
    pub attackers: Vec<(SlabKey, Attackers)>,
    /// The running buffs of each monster that has any, by slot, in table order (`buffs.md` §1).
    pub effects: Vec<(SlabKey, Vec<BuffState>)>,
}

/// A running buff of a [`Snapshot`] (`docs/spec/combat/buffs.md` §1): what a restore cannot take from its card, and
/// the next tick of each of its effects in the order they were made. The rest (its group, level, marks, slots) is the
/// card's in the recording's content: a snapshot refuses buffs of an older version ([`SnapshotError::OlderBuffs`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuffState {
    /// The card.
    pub card: ids::CardId,
    /// Its caster's level.
    pub level: u8,
    /// Its caster.
    pub caster: Option<world::Entity>,
    /// When it landed or started over.
    pub started: GameTime,
    /// When it ends.
    pub ends: Option<GameTime>,
    /// When its side effects start, while they wait.
    pub side_at: Option<GameTime>,
    /// The version its slots were copied from.
    pub version: content::ContentVersion,
    /// Each effect's next periodic tick.
    pub next: Vec<Option<GameTime>>,
    /// It lasts while its holder stays transformed ([`world::Buff::while_transformed`]).
    pub while_transformed: bool,
    /// It lasts while a companion grants it ([`world::Buff::while_companion`]).
    pub while_companion: bool,
}

impl BuffState {
    /// The states of an entity's running buffs.
    #[must_use]
    pub fn all(effects: Option<&world::Effects>) -> Vec<Self> {
        effects
            .into_iter()
            .flat_map(|effects| {
                effects.buffs().iter().map(|buff| Self {
                    card: buff.card,
                    level: buff.level,
                    caster: buff.caster,
                    started: buff.started,
                    ends: buff.ends,
                    side_at: buff.side_at,
                    version: buff.version,
                    next: effects
                        .effects()
                        .iter()
                        .filter(|effect| effect.card == buff.card)
                        .map(|effect| effect.next)
                        .collect(),
                    while_transformed: buff.while_transformed,
                    while_companion: buff.while_companion,
                })
            })
            .collect()
    }
}

/// An entity's running buffs from their states and `content`; `None` for none.
fn restore_effects(content: &Content, states: &[BuffState]) -> Result<Option<Box<world::Effects>>, RestoreError> {
    if states.is_empty() {
        return Ok(None);
    }
    let mut effects = Box::<world::Effects>::default();
    for state in states {
        let def = content.card(state.card).ok_or(RestoreError::Inconsistent(
            "a running buff's card is not in the content",
        ))?;
        let mut buff = world::Buff::new(def, state.level, state.caster, state.started, state.version);
        buff.ends = state.ends;
        buff.side_at = state.side_at;
        buff.while_transformed = state.while_transformed;
        buff.while_companion = state.while_companion;
        effects.restore(buff, def, &state.next);
    }
    Ok(Some(effects))
}

/// A player of a [`Snapshot`]: every field of the world's [`Player`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayerState {
    /// Its slot and generation in the players table.
    pub key: SlabKey,
    /// Its session.
    pub session: SessionId,
    /// Its account.
    pub account: AccountId,
    /// What the account may do.
    pub role: Role,
    /// Its channel.
    pub channel: ChannelId,
    /// Its client's codepage.
    pub codepage: Codepage,
    /// Its character.
    pub character: CharacterId,
    /// Its name.
    pub name: Box<str>,
    /// How it looks.
    pub appearance: Appearance,
    /// Its levels.
    pub levels: Levels,
    /// Hit points.
    pub hp: u32,
    /// Mana points.
    pub mp: u32,
    /// Speed.
    pub speed: u8,
    /// The direction it faces.
    pub direction: u8,
    /// Its flags.
    pub flags: PlayerFlags,
    /// The last walk the server accepted.
    pub last_walk: Option<Walk>,
    /// How long after the last walk was accepted the player owes walking time (`world::Player::walk_owed_ms`).
    pub walk_owed_ms: u32,
    /// When it last sat down or stood up.
    pub rested_at: Option<GameTime>,
    /// When it last entered a map.
    pub map_changed_at: GameTime,
    /// Its save state.
    pub save: SaveState,
    /// Its items, tattoos and item events waiting to be stored, and whether they changed since its last save.
    pub items: Inventory,
    /// Its learned skills, quick bar and saved buffs.
    pub progress: Progress,
    /// Whether its progress changed since its last save.
    pub progress_changed: bool,
    /// Its state in combat (a game master's trace left out).
    pub fight: Fight,
    /// Its running buffs.
    pub effects: Vec<BuffState>,
    /// Its transformation by its specialist card.
    pub specialist: Option<Transformation>,
    /// Its companions' records, by kind then slot (format 12).
    pub companions: Vec<Companion>,
    /// Its team order waiting for its bar.
    pub team_delay: Option<TeamDelay>,
    /// Its cell, on the instance that lists it; `None` when it stands on no map.
    pub cell: Option<CellPos>,
    /// The answer of a durable action held for it, with the save it waits for (format 13, D141).
    pub held: Option<HeldAnswer>,
    /// The outcomes forced for its next attempts, with their counts (format 13, D143).
    pub forced: Vec<(ForcedOutcome, u16)>,
    /// The window open for it (format 13, D133).
    pub window: Option<WindowState>,
    /// When it last used a recovery potion, while that is kept (format 13).
    pub potion: Option<GameTime>,
    /// Its side of a trade (format 14, D157).
    pub trade: Option<world::TradeSide>,
    /// Its social cache (format 14, D157): whom it blacklisted, its family, its last speaker; `None` when the realm
    /// gave none yet.
    pub social_cache: Option<world::social::SocialCache>,
    /// What a game master's commands set on it (D175, council R1-4): speed, size, zoom, god mode; all unset when none.
    pub gm: world::PlayerOverrides,
}

/// An open window of a [`PlayerState`] (D133): its NPC by its instance's index in [`Snapshot::instances`] and its
/// slot there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowState {
    /// The window.
    pub window: world::WindowKind,
    /// Its NPC: the instance's index and the NPC's slot.
    pub npc: Option<(usize, SlabKey)>,
    /// The content version it was opened under.
    pub version: content::ContentVersion,
    /// A crafting window's recipe shown last (the item it makes) and the version it was shown under.
    pub shown: Option<(ids::ItemVnum, content::ContentVersion)>,
}

/// An engine timer of a [`Snapshot`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimerState {
    /// A player's periodic save.
    Save {
        /// The player, by index in [`Snapshot::players`].
        player: usize,
        /// When.
        at: GameTime,
    },
    /// The next save of a player's held answer whose save failed (format 13, D141).
    DurableRetry {
        /// The player, by index in [`Snapshot::players`].
        player: usize,
        /// When.
        at: GameTime,
    },
    /// A warm map instance's wind-down.
    WindDown {
        /// The instance, by index in [`Snapshot::instances`].
        instance: usize,
        /// When.
        at: GameTime,
    },
}

/// Why a shard's state cannot be captured now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnapshotError {
    /// The shard stopped.
    Stopped,
    /// Systems have this many timers pending; their handlers cannot be written down.
    SystemTimers(usize),
    /// The step's output was not flushed yet: the host flushes before it starts a recording.
    OutputPending,
    /// The host did not take what the shard asked of it yet.
    OutboundPending,
    /// This many reconcile items of a commit wait: they hold the version before it, which a recording cannot carry.
    Reconciling(usize),
    /// This many pins hold a version older than the one the shard runs on, which a recording cannot carry.
    OlderPins(usize),
    /// This many running buffs were copied from a version older than the one the shard runs on, which a recording
    /// cannot carry (it restores a buff from its card in the recording's content).
    OlderBuffs(usize),
}

impl core::fmt::Display for SnapshotError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Stopped => f.write_str("the shard stopped"),
            Self::SystemTimers(n) => write!(f, "systems have {n} timers pending, which a recording cannot restore"),
            Self::OutputPending => f.write_str("the step's output is not flushed yet"),
            Self::OutboundPending => f.write_str("the host has not taken the shard's messages yet"),
            Self::Reconciling(n) => write!(f, "{n} reconcile items of a content commit wait; try again"),
            Self::OlderPins(n) => write!(
                f,
                "{n} pins hold an older content version, which a recording cannot restore"
            ),
            Self::OlderBuffs(n) => write!(
                f,
                "{n} running buffs come from an older content version, which a recording cannot restore"
            ),
        }
    }
}

impl std::error::Error for SnapshotError {}

/// Why a snapshot does not restore.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RestoreError {
    /// An index names no player or instance, a player is listed on two instances, or a listed player has no cell.
    Inconsistent(&'static str),
    /// The world refused a player (two with one session or character).
    World(WorldError),
    /// The tables' layout contradicts itself.
    Layout(SlabLayoutError),
    /// A pin names a system the registry does not have.
    UnknownSystem(Box<str>),
}

impl core::fmt::Display for RestoreError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Inconsistent(what) => write!(f, "the snapshot is inconsistent: {what}"),
            Self::World(error) => write!(f, "the snapshot does not restore: {error}"),
            Self::Layout(error) => write!(f, "the snapshot's table layout does not restore: {error}"),
            Self::UnknownSystem(system) => write!(f, "a pin names system `{system}`, which this build does not run"),
        }
    }
}

impl std::error::Error for RestoreError {}

impl From<WorldError> for RestoreError {
    fn from(error: WorldError) -> Self {
        Self::World(error)
    }
}

impl Shard {
    /// The shard's state now (see [`Snapshot`]).
    ///
    /// # Errors
    /// [`SnapshotError`] when it cannot be captured now.
    pub fn snapshot(&mut self) -> Result<Snapshot, SnapshotError> {
        let state = &mut self.state;
        if state.stopped {
            return Err(SnapshotError::Stopped);
        }
        if !state.system_timers.is_empty() {
            return Err(SnapshotError::SystemTimers(state.system_timers.len()));
        }
        if state.world.has_output() {
            return Err(SnapshotError::OutputPending);
        }
        if !state.outbound.is_empty() {
            return Err(SnapshotError::OutboundPending);
        }
        let reconciling = state.reconciling.pending();
        if reconciling > 0 {
            return Err(SnapshotError::Reconciling(reconciling));
        }
        let version = self.env.content.version();
        let older = state.pins.iter().filter(|(_, pin)| pin.version() != version).count();
        if older > 0 {
            return Err(SnapshotError::OlderPins(older));
        }
        let older_buffs = older_buffs(&state.world, version);
        if older_buffs > 0 {
            return Err(SnapshotError::OlderBuffs(older_buffs));
        }
        let pins = state
            .pins
            .iter()
            .map(|(key, pin)| PinState {
                key,
                system: pin.system().into(),
                since: pin.since(),
            })
            .collect();
        let world = &state.world;
        let instance_index: BTreeMap<MapInstanceId, usize> =
            world.instances().enumerate().map(|(n, (id, _))| (id, n)).collect();
        let player_index: BTreeMap<PlayerKey, usize> =
            world.players().enumerate().map(|(n, (key, _))| (key, n)).collect();
        let instances = world
            .instances()
            .map(|(id, instance)| InstanceState {
                key: id.slab_key(),
                map: instance.map(),
                channel: instance.channel(),
                base: world.base_instance(instance.channel(), instance.map()) == Some(id),
                warm_since: match instance.lifecycle() {
                    Lifecycle::Active => None,
                    Lifecycle::Warm { since } => Some(since),
                },
                players: instance
                    .players()
                    .iter()
                    .filter_map(|key| player_index.get(key).copied())
                    .collect(),
                population: PopulationState {
                    next_client_id: instance.next_client_id(),
                    monsters: world.monsters(id).map(|(key, m)| (key.slab_key(), *m)).collect(),
                    free_monsters: world.free_monster_slots(id),
                    npcs: world.npcs(id).map(|(key, n)| (key.slab_key(), *n)).collect(),
                    free_npcs: world.free_npc_slots(id),
                    ground: world.ground_items(id).map(|(key, g)| (key.slab_key(), *g)).collect(),
                    free_ground: world.free_ground_slots(id),
                    mates: world
                        .mates(id)
                        .map(|(key, m)| {
                            let mut mate = m.clone();
                            mate.effects = None;
                            mate.sheet = None;
                            (key.slab_key(), mate)
                        })
                        .collect(),
                    free_mates: world.free_mate_slots(id),
                    mate_effects: world
                        .mates(id)
                        .map(|(key, m)| (key.slab_key(), BuffState::all(m.effects.as_deref())))
                        .filter(|(_, states)| !states.is_empty())
                        .collect(),
                    respawns: instance.respawns().to_vec(),
                    attackers: world
                        .monsters(id)
                        .filter(|(key, _)| !world.attackers(*key).is_empty())
                        .map(|(key, _)| {
                            let mut list = Attackers::default();
                            for attacker in world.attackers(key) {
                                list.note_damage(attacker.entity, attacker.last, attacker.damage);
                            }
                            (key.slab_key(), list)
                        })
                        .collect(),
                    effects: world
                        .buffed_monsters(id)
                        .map(|(key, effects)| (key.slab_key(), BuffState::all(Some(effects))))
                        .filter(|(_, states)| !states.is_empty())
                        .collect(),
                },
            })
            .collect();
        let players = world
            .players()
            .map(|(key, player)| PlayerState {
                key: key.slab_key(),
                session: player.session(),
                account: player.account(),
                role: player.role(),
                channel: player.channel(),
                codepage: player.codepage(),
                character: player.character(),
                name: player.name.clone(),
                appearance: player.appearance,
                levels: player.levels,
                hp: player.hp,
                mp: player.mp,
                speed: player.speed,
                direction: player.direction,
                flags: player.flags,
                last_walk: player.last_walk,
                walk_owed_ms: player.walk_owed_ms,
                rested_at: player.rested_at(),
                map_changed_at: player.map_changed_at(),
                progress: player.progress().clone(),
                progress_changed: player.progress_changed(),
                fight: Fight {
                    trace: None,
                    ..(*player.fight).clone()
                },
                effects: BuffState::all(player.effects.as_deref()),
                specialist: player.specialist.as_deref().cloned(),
                companions: player.companions().map(Companions::records).unwrap_or_default(),
                team_delay: player.companions().and_then(|c| c.delay),
                save: player.save(),
                items: player.items().clone(),
                cell: player.location().map(|at| at.cell),
                held: player.interaction().and_then(|i| i.held().cloned()),
                forced: player.interaction().map(|i| i.forced().collect()).unwrap_or_default(),
                window: player.window().map(|open| WindowState {
                    window: open.window,
                    npc: open
                        .npc
                        .and_then(|npc| Some((*instance_index.get(&npc.instance())?, npc.slab_key()))),
                    version: open.version,
                    shown: open.shown,
                }),
                potion: player.interaction().and_then(world::Interaction::potion),
                trade: player.trade().cloned(),
                social_cache: world.social().cache(key).cloned(),
                gm: world.gm_overrides().of(key),
            })
            .collect();
        // Timers that would fire as no-ops (a player gone, an instance woken since) are left out.
        let timers = state
            .timers
            .pending()
            .into_iter()
            .filter_map(|(at, _, timer)| match *timer {
                EngineTimer::Save { player } => {
                    player_index.get(&player).map(|&player| TimerState::Save { player, at })
                }
                EngineTimer::DurableRetry { player } => player_index
                    .get(&player)
                    .map(|&player| TimerState::DurableRetry { player, at }),
                EngineTimer::WindDown { instance, epoch } => world
                    .instance(instance)
                    .filter(|map| map.warm_epoch() == epoch && map.players().is_empty())
                    .and(instance_index.get(&instance))
                    .map(|&instance| TimerState::WindDown { instance, at }),
            })
            .collect();
        Ok(Snapshot {
            now: state.now,
            rng: state.rng.state(),
            next_tick: state.next_tick,
            instances,
            players,
            free_players: world.free_player_slots(),
            free_instances: world.free_instance_slots(),
            timers,
            pins,
            next_pin: state.pins.next_key(),
            item_ids: world.item_ids().clone(),
            item_block: world.item_block().clone(),
            day: world.day(),
            next_joint: state.next_joint,
            next_group: world.social().groups.next_id(),
            invitations: world.social().invitations.iter().collect(),
        })
    }

    /// A shard in the state of `snapshot`, on `content` with the systems of `registry`: what a recording's replay
    /// starts from. Nothing is sent: the players stand where they stood, without a join sequence.
    ///
    /// # Errors
    /// [`RestoreError`] when the snapshot contradicts itself.
    pub fn restore(
        config: ShardConfig,
        content: Arc<Content>,
        registry: Arc<Registry>,
        snapshot: &Snapshot,
    ) -> Result<Self, RestoreError> {
        let mut shard = Self::new(config, content, registry);
        let state = &mut shard.state;
        state.now = snapshot.now;
        state.rng = Rng::from_state(snapshot.rng);
        state.next_tick = snapshot.next_tick;
        let player_keys: Vec<SlabKey> = snapshot.players.iter().map(|player| player.key).collect();
        let instance_keys: Vec<SlabKey> = snapshot.instances.iter().map(|instance| instance.key).collect();
        state
            .world
            .prepare_layout(
                &player_keys,
                &snapshot.free_players,
                &instance_keys,
                &snapshot.free_instances,
            )
            .map_err(RestoreError::Layout)?;

        let mut instances = Vec::with_capacity(snapshot.instances.len());
        for instance in &snapshot.instances {
            let since = instance.warm_since.unwrap_or(snapshot.now);
            let id = if instance.base {
                let (id, created) = state.world.open_base_instance(instance.channel, instance.map, since);
                if !created {
                    return Err(RestoreError::Inconsistent("two base instances of one map and channel"));
                }
                id
            } else {
                state.world.open_instance(instance.channel, instance.map, since)
            };
            if id.slab_key() != instance.key {
                return Err(RestoreError::Inconsistent("an instance did not get its recorded slot"));
            }
            restore_population(&mut state.world, &shard.env.content, id, &instance.population)?;
            instances.push(id);
        }
        let mut players = Vec::with_capacity(snapshot.players.len());
        for saved in &snapshot.players {
            let mut player = Player::new(NewPlayer {
                character: saved.character,
                account: saved.account,
                session: saved.session,
                role: saved.role,
                channel: saved.channel,
                codepage: saved.codepage,
                name: saved.name.clone(),
                appearance: saved.appearance,
                levels: saved.levels,
                hp: saved.hp,
                mp: saved.mp,
                speed: saved.speed,
                items: saved.items.clone(),
                progress: saved.progress.clone(),
                companions: {
                    let mut companions = Companions::restore(saved.companions.iter().cloned());
                    companions.delay = saved.team_delay;
                    companions
                },
                save_version: saved.save.version,
            });
            if saved.progress_changed {
                player.mark_progress_changed();
            }
            player.direction = saved.direction;
            player.flags = saved.flags;
            player.effects = restore_effects(&shard.env.content, &saved.effects)?;
            player.specialist = saved.specialist.clone().map(Box::new);
            // The sheet is derived: rebuilt from the recording's content, as its client was last shown it (a placed
            // player's window is its sheet's after every change; a player between maps gets it at its next join).
            let family = saved
                .social_cache
                .as_ref()
                .map_or(0, world::social::SocialCache::family_percent);
            let shown = player.rebuild_stats(&*shard.env.content, family);
            player.stats.shown = saved.cell.is_some().then_some(shown);
            for &(outcome, count) in &saved.forced {
                player.force(outcome, count);
            }
            if let Some(at) = saved.potion {
                player.note_potion(at);
            }
            if let Some(trade) = saved.trade.clone() {
                *player.trade_mut() = trade;
            }
            if let Some(open) = saved.window {
                let npc = match open.npc {
                    Some((instance, slot)) => Some(world::NpcKey::from_parts(
                        *instances.get(instance).ok_or(RestoreError::Inconsistent(
                            "a window names an instance that does not exist",
                        ))?,
                        slot,
                    )),
                    None => None,
                };
                player.open_window(world::OpenWindow {
                    window: open.window,
                    npc,
                    version: open.version,
                    shown: open.shown,
                });
            }
            player.last_walk = saved.last_walk;
            player.walk_owed_ms = saved.walk_owed_ms;
            player.set_rested_at(saved.rested_at);
            *player.fight = saved.fight.clone();
            let key = state.world.insert_player(player)?;
            if key.slab_key() != saved.key {
                return Err(RestoreError::Inconsistent("a player did not get its recorded slot"));
            }
            state.world.entered_map(key, saved.map_changed_at);
            if let Some(held) = saved.held.clone() {
                state.world.restore_held(key, held);
            }
            if let Some(cache) = saved.social_cache.clone() {
                *state.world.social_mut().cache_mut(key) = cache;
            }
            // Before anything rebuilds its sheet in the replay (the recorded speed already holds the override).
            for kind in world::GmOverrideKind::ALL {
                if let Some(value) = saved.gm.get(kind) {
                    state.world.set_gm_override(key, value)?;
                }
            }
            players.push(key);
        }
        let mut placed = vec![false; players.len()];
        for (instance, &id) in snapshot.instances.iter().zip(&instances) {
            if instance.warm_since.is_some() != instance.players.is_empty() {
                return Err(RestoreError::Inconsistent(
                    "an instance is warm with players, or active without",
                ));
            }
            for &index in &instance.players {
                let (Some(&key), Some(saved), Some(seen)) =
                    (players.get(index), snapshot.players.get(index), placed.get_mut(index))
                else {
                    return Err(RestoreError::Inconsistent(
                        "an instance lists a player that does not exist",
                    ));
                };
                let (false, Some(cell)) = (*seen, saved.cell) else {
                    return Err(RestoreError::Inconsistent(
                        "a player is on two instances, or listed without a cell",
                    ));
                };
                *seen = true;
                state.world.attach(key, id, cell)?;
            }
        }
        // The mates, once their owners stand on their maps: each links its owner's record back.
        for (instance, &id) in snapshot.instances.iter().zip(&instances) {
            restore_mates(&mut state.world, &shard.env.content, id, &instance.population)?;
        }
        for ((saved, &key), seen) in snapshot.players.iter().zip(&players).zip(&placed) {
            if saved.cell.is_some() && !seen {
                return Err(RestoreError::Inconsistent(
                    "a player has a cell but no instance lists it",
                ));
            }
            // After the attach, which marks a moved player dirty: the saved state is the recorded one.
            if let Some(save) = state.world.save_state_mut(key) {
                *save = saved.save;
            }
        }
        for timer in &snapshot.timers {
            match *timer {
                TimerState::Save { player, at } => {
                    let &key = players
                        .get(player)
                        .ok_or(RestoreError::Inconsistent("a save timer names no player"))?;
                    let timer = state.timers.schedule(at, EngineTimer::Save { player: key });
                    state.save_timers.insert(key, timer);
                }
                TimerState::DurableRetry { player, at } => {
                    let &key = players
                        .get(player)
                        .ok_or(RestoreError::Inconsistent("a held answer's retry names no player"))?;
                    let timer = state.timers.schedule(at, EngineTimer::DurableRetry { player: key });
                    state.durable_retries.insert(key, timer);
                }
                TimerState::WindDown { instance, at } => {
                    let &id = instances
                        .get(instance)
                        .ok_or(RestoreError::Inconsistent("a wind-down names no instance"))?;
                    let epoch = state.world.instance(id).map_or(0, world::MapInstance::warm_epoch);
                    let timer = state.timers.schedule(at, EngineTimer::WindDown { instance: id, epoch });
                    state.wind_downs.insert(id, timer);
                }
            }
        }
        *state.world.item_ids_mut() = snapshot.item_ids.clone();
        *state.world.item_block_mut() = snapshot.item_block.clone();
        state.world.set_day(snapshot.day);
        state.next_joint = snapshot.next_joint;
        state.world.social_mut().groups.set_next_id(snapshot.next_group);
        for &(from, to, kind, expires) in &snapshot.invitations {
            state.world.social_mut().invitations.invite(from, to, kind, expires);
        }
        let pins = &mut state.pins;
        pins.resume_at(snapshot.next_pin);
        for pin in &snapshot.pins {
            let system = registry_system(&shard.env.registry, &pin.system)
                .ok_or_else(|| RestoreError::UnknownSystem(pin.system.clone()))?;
            pins.restore(
                pin.key,
                Arc::clone(&shard.env.content),
                system,
                pin.since,
                snapshot.next_pin,
            );
        }
        Ok(shard)
    }
}

/// The slots of a table's rows.
fn keys<T>(rows: &[(SlabKey, T)]) -> Vec<SlabKey> {
    rows.iter().map(|(key, _)| *key).collect()
}

/// Puts an instance's monsters, NPCs and ground items back in their recorded slots, with its client ID counter and
/// respawns, before any player stands on it.
fn restore_population(
    world: &mut world::World,
    content: &Content,
    id: MapInstanceId,
    population: &PopulationState,
) -> Result<(), RestoreError> {
    let (monsters, npcs, ground, mates) = (
        keys(&population.monsters),
        keys(&population.npcs),
        keys(&population.ground),
        keys(&population.mates),
    );
    let layout = PopulationLayout {
        monsters: &monsters,
        free_monsters: &population.free_monsters,
        npcs: &npcs,
        free_npcs: &population.free_npcs,
        ground: &ground,
        free_ground: &population.free_ground,
        mates: &mates,
        free_mates: &population.free_mates,
        next_client_id: population.next_client_id,
    };
    world.prepare_population(id, &layout).map_err(RestoreError::Layout)?;
    let slot = RestoreError::Inconsistent("an entity did not get its recorded slot");
    for &(key, monster) in &population.monsters {
        if world.restore_monster(id, monster)?.slab_key() != key {
            return Err(slot);
        }
    }
    for &(key, npc) in &population.npcs {
        if world.restore_npc(id, npc)?.slab_key() != key {
            return Err(slot);
        }
    }
    for &(key, item) in &population.ground {
        if world.restore_ground_item(id, item)?.slab_key() != key {
            return Err(slot);
        }
    }
    for respawn in &population.respawns {
        world.schedule_respawn(id, respawn.due, respawn.spawn)?;
    }
    // Noted in their order, each list comes back as it was (each entity once, at most `ATTACKERS`).
    for &(key, list) in &population.attackers {
        let monster = world::MonsterKey::from_parts(id, key);
        for attacker in list.as_slice() {
            world.note_damage(monster, attacker.entity, attacker.last, attacker.damage)?;
        }
    }
    // Each buffed monster's buffs, and its overlay rebuilt from them at its kind's level.
    for (key, states) in &population.effects {
        let monster = world::MonsterKey::from_parts(id, *key);
        let level = world
            .monster(monster)
            .and_then(|m| content.monster(m.vnum))
            .map_or(1, |def| def.level);
        let Some(mut restored) = restore_effects(content, states)? else {
            continue;
        };
        restored.rebuild_overlay(level);
        let entity = world::Entity::Monster(monster);
        let slot = world
            .effects_mut(entity)
            .ok_or(RestoreError::Inconsistent("a buffed monster is not on its instance"))?;
        *slot = *restored;
    }
    Ok(())
}

/// Puts an instance's mates back in their recorded slots (laid out by [`restore_population`]), after their owners,
/// with their buffs (the overlay rebuilt at their record's level) and their stat sheets rebuilt.
fn restore_mates(
    world: &mut world::World,
    content: &Content,
    id: MapInstanceId,
    population: &PopulationState,
) -> Result<(), RestoreError> {
    for (key, mate) in &population.mates {
        let owner = world.player(mate.owner());
        if owner.and_then(Player::instance) != Some(id)
            || owner
                .and_then(Player::companions)
                .and_then(|c| c.get(mate.companion()))
                .is_none_or(|record| !record.in_team)
        {
            return Err(RestoreError::Inconsistent(
                "a mate's owner is not on its instance, or has no such team member",
            ));
        }
        if world.restore_mate(id, mate.clone())?.slab_key() != *key {
            return Err(RestoreError::Inconsistent("an entity did not get its recorded slot"));
        }
    }
    for (key, states) in &population.mate_effects {
        let mate = world::MateKey::from_parts(id, *key);
        let level = world.mate_record(mate).map_or(1, |(_, record)| record.level);
        let Some(mut restored) = restore_effects(content, states)? else {
            continue;
        };
        restored.rebuild_overlay(level);
        let slot = world
            .effects_mut(world::Entity::Mate(mate))
            .ok_or(RestoreError::Inconsistent("a buffed mate is not on its instance"))?;
        *slot = *restored;
    }
    // Their sheets, derived and never recorded, rebuilt from their records, gear and buffs (task 6.5).
    for (key, _) in &population.mates {
        let mate = world::MateKey::from_parts(id, *key);
        let def = world
            .mate_record(mate)
            .and_then(|(_, record)| content.monster(record.vnum));
        if let Some(def) = def {
            world.rebuild_mate_sheet(mate, def, content.companions(), content);
        }
    }
    Ok(())
}

/// How many running buffs of the world were copied from another version than `version`.
fn older_buffs(world: &world::World, version: content::ContentVersion) -> usize {
    let players = world.players().filter_map(|(_, p)| p.effects.as_deref());
    let monsters = world
        .instances()
        .flat_map(|(id, _)| world.buffed_monsters(id).map(|(_, effects)| effects));
    let mates = world
        .instances()
        .flat_map(|(id, _)| world.mates(id).filter_map(|(_, mate)| mate.effects.as_deref()));
    players
        .chain(monsters)
        .chain(mates)
        .flat_map(world::Effects::buffs)
        .filter(|buff| buff.version != version)
        .count()
}

/// The registry's name of a system (a `'static` name, as pins hold).
fn registry_system(registry: &Registry, name: &str) -> Option<&'static str> {
    registry.systems().iter().copied().find(|system| *system == name)
}
