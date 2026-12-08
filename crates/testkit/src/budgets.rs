//! The performance and memory budgets of plan §11 (`docs/spec/toolkit/budgets.md`): where their numbers are, how a
//! measurement is reported, and the harness that measures a shard's step.
//!
//! - [`runtime_budgets`] reads the `runtime` section of `xtask/budgets.json`; [`check`] compares a measurement with
//!   its budget and reports it to `xtask mem` and `xtask bench` (a file per measurement in the folder
//!   `NOSVIBE_MEASUREMENTS` names, when set).
//! - [`StepBench`] drives one shard with the game's systems the way the host does (a message, the timers and ticks,
//!   the flush, the host's part), without the simulator's transcript and codec, so the counting allocator and the
//!   clock see only the shard's own work.
//! - [`bench_system`]: a test system that handles `bench_mv <x> <y>` like a walk (reads a `walk`-shaped line, moves
//!   the player, broadcasts `mv` to the rest of the map): the engine's parse, dispatch and broadcast path alone,
//!   without movement's checks. Movement's own `walk` ([`WALK_EAST`], [`WALK_BACK`]) is measured on the same harness.
//! - `bench_horde <vnum> <count>` ([`BENCH_HORDE`]): `count` monsters of `vnum` on random walkable cells of the
//!   sender's map, with full HP, and [`BENCH_HP`] for the map's players, who keep being chased: the AI's load (`ai_tick_ns`, task 5.3); [`StepBench::tick`] times one map tick.
//! - [`StepBench::geared`]: players wearing a full set ([`geared_character`]), for the equip path ([`WEAR_SWAP`]):
//!   the equip rules, the move, the item events, the sheet's rebuild and the packets (task 4.7, D71).
//! - [`HitBench`]: one hit of the damage pipeline, player → monster, full gear, trace off (`hit_pipeline_*`, phase 5
//!   D102).
//! - `bench_buff` ([`BENCH_BUFF`], [`BUFF_AGAIN`]): a card put on the sender, as a skill's or a proc's card is
//!   (`buff_cycle_*`, task 5.7).
//! - [`StepBench::fighters`], `bench_target` and `bench_rearm` ([`BENCH_TARGET`], [`BENCH_REARM`]): players who know
//!   the synthetic skills, a monster next to the sender that never dies, and a line that makes the sender's skills
//!   ready again (and the fighters' HP full): one `u_s` on a monster after it, with its checks, the pipeline and
//!   `su` (`skill_dispatch_*`, phase 5 D102).
//! - [`StepBench::with_pets`] and `bench_mate_rearm` ([`BENCH_MATE_REARM`]): players with a pet in their team (the
//!   synthetic monster 1), and a line that also makes the sender's companions ready again (their cooldowns dropped,
//!   their HP and MP full): one `suctl` on a monster after it ([`StepBench::mate_attack_line`]), the companions'
//!   checks, combat's pipeline and `su` (`mate_attack_*`, task 6.6).

use content::{CellPos, Content};
use game_api::items::{ItemInstance, ItemPlace};
use game_api::{Audience, Ctx, PacketError, Registrar, Registry, RegistryBuilder, RegistryErrors};
use ids::{
    AccountId, ChannelId, CharacterId, Class, EquipSlot, Gender, HairColor, HairStyle, ItemInstanceId, MapId, Pocket,
};
use packets::entity::EntityRef;
use packets::movement::Moved;
use proto::Region;
use shard::{CharacterRecord, Inbound, PacketBatch, PacketQueues, Shard, ShardConfig};
use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use world::{GameTime, PlayerKey, Role, SessionId};

/// The environment variable naming the folder measurements are written to (`xtask mem`, `xtask bench`).
pub const MEASUREMENTS_ENV: &str = "NOSVIBE_MEASUREMENTS";

/// `xtask/budgets.json`, from this crate's folder.
#[must_use]
pub fn budgets_file() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../xtask/budgets.json")
}

/// Why the budgets do not read.
#[derive(Debug)]
pub enum BudgetsError {
    /// The file could not be read.
    Io(std::io::Error),
    /// It is not the JSON it should be.
    Json(serde_json::Error),
    /// It has no `runtime` section of numbers.
    NoRuntimeSection,
}

impl fmt::Display for BudgetsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "xtask/budgets.json: {error}"),
            Self::Json(error) => write!(f, "xtask/budgets.json: {error}"),
            Self::NoRuntimeSection => f.write_str("xtask/budgets.json has no `runtime` section of numbers"),
        }
    }
}

impl std::error::Error for BudgetsError {}

/// The `runtime` section of `xtask/budgets.json`: each budget's name and number (units are in the name).
///
/// # Errors
/// [`BudgetsError`].
pub fn runtime_budgets() -> Result<BTreeMap<String, f64>, BudgetsError> {
    let text = std::fs::read_to_string(budgets_file()).map_err(BudgetsError::Io)?;
    let value: serde_json::Value = serde_json::from_str(&text).map_err(BudgetsError::Json)?;
    let section = value
        .get("runtime")
        .and_then(serde_json::Value::as_object)
        .ok_or(BudgetsError::NoRuntimeSection)?;
    section
        .iter()
        .map(|(name, number)| {
            number
                .as_f64()
                .map(|number| (name.clone(), number))
                .ok_or(BudgetsError::NoRuntimeSection)
        })
        .collect()
}

/// Writes a measurement for `xtask mem` and `xtask bench`, when `NOSVIBE_MEASUREMENTS` names a folder: one file per
/// measurement, named after it, holding the number.
///
/// # Panics
/// When the folder is named but the file cannot be written.
pub fn report(name: &str, value: f64) {
    if let Some(dir) = std::env::var_os(MEASUREMENTS_ENV) {
        let dir = PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display()));
        let path = dir.join(name);
        std::fs::write(&path, format!("{value}\n")).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    }
}

/// Reports a measurement and checks it against its budget.
///
/// # Errors
/// A message when it exceeds its budget, or when it has none or the budgets do not read.
pub fn check(name: &str, value: f64) -> Result<(), String> {
    report(name, value);
    let budgets = runtime_budgets().map_err(|e| e.to_string())?;
    let budget = budgets
        .get(name)
        .ok_or_else(|| format!("`{name}` has no budget in xtask/budgets.json"))?;
    if value > *budget {
        return Err(format!("`{name}`: {value} exceeds its budget of {budget}"));
    }
    Ok(())
}

/// A `walk` of a [`StepBench`] player from (12, 6) one cell east, at a swordsman's speed (14), with the client's check
/// value: movement accepts it and shows it to the rest of the map. One cell lasts 178 ms at 14, so a player walks at
/// most one in 149 ms for long (the walk budget, `docs/spec/world/movement.md` §2.7): ten players taking turns wait
/// 10 ms more after each [`StepBench::send`] ([`StepBench::wait`]).
pub const WALK_EAST: &str = "walk 13 6 1 14";
/// The way back of [`WALK_EAST`].
pub const WALK_BACK: &str = "walk 12 6 0 14";
/// A `walk` 11 cells west of (12, 6), beyond a swordsman's 10.6: refused, with `cond` and `tp` to the map.
pub const WALK_TOO_FAR: &str = "walk 1 6 1 14";

/// The header of [`bench_system`]'s walk-shaped packet.
pub const BENCH_MV: &str = "bench_mv";

/// The header of [`bench_system`]'s horde: `bench_horde <vnum> <count>`.
pub const BENCH_HORDE: &str = "bench_horde";

/// The header of [`bench_system`]'s target: `bench_target <vnum>`, one monster of `vnum` on the cell east of the
/// sender, standing still, with [`BENCH_HP`].
pub const BENCH_TARGET: &str = "bench_target";

/// The header of [`bench_system`]'s rearm: `bench_rearm`: the sender's cooldowns and cast dropped, its HP and every
/// monster's of its instance set to [`BENCH_HP`], so the next `u_s` is used and hits.
pub const BENCH_REARM: &str = "bench_rearm";

/// The header of [`bench_system`]'s companions' rearm: `bench_mate_rearm`: what [`BENCH_REARM`] does, and the
/// sender's team members' attacks ready again, their HP and MP [`BENCH_HP`], so the next `suctl` lands.
pub const BENCH_MATE_REARM: &str = "bench_mate_rearm";

/// The header of [`bench_system`]'s specialist rearm: `bench_sp_rearm`: the sender's cooldown after turning back dropped
/// and its bar started at time 0, so the next `sl 1` transforms (the transform bench, `transform_allocations`).
pub const BENCH_SP_REARM: &str = "bench_sp_rearm";

/// The header of [`bench_system`]'s buff: `bench_buff <card>`: the card put on the sender, cast by itself at its
/// level (`CardApplied`, as a skill's or a proc's card): the buffs bench (`buff_cycle_*`).
pub const BENCH_BUFF: &str = "bench_buff";

/// The bench system's packet that forces the player's next upgrade attempt to fail ([`StepBench::upgraders`]).
pub const BENCH_FORCE: &str = "bench_force";

/// The buffs bench's line: card 4 of the synthetic content (attack +10 for 5 s) again on the sender. Once it runs,
/// each one ends the running card and starts it over: its end and its start, `bf`, the sheet rebuilt.
pub const BUFF_AGAIN: &str = "bench_buff 4";

/// The HP of the skill bench's fighters: no hit kills them.
pub const BENCH_HP: u32 = 1_000_000_000;

/// The skill bench's use: skill 200 (cast ID 0, the synthetic basic attack) on the monster `bench_target` puts
/// first on the town, client ID 2 (after the town's NPC).
pub const SKILL_ON_TARGET: &str = "u_s 0 3 2";

content::declare_reads!(
    /// What [`bench_system`] reads: a monster kind's maxima and a map's walkable cells, for its horde.
    pub struct BenchReads {
        Monsters: ReadAtUse,
        MapGrid: ReadAtUse,
    }
);

/// The name [`bench_system`] registers under.
pub const BENCH_SYSTEM: &str = "bench";

/// A test system: `bench_mv <x> <y> <check> <speed>` moves the player and tells the rest of its map `mv`, the way
/// the movement system answers a `walk` (see the module documentation).
pub fn bench_system(r: &mut Registrar<'_>) {
    r.reads::<BenchReads>();
    r.packet(BENCH_MV, bench_mv);
    r.packet(BENCH_HORDE, bench_horde);
    r.packet(BENCH_TARGET, bench_target);
    r.packet(BENCH_REARM, bench_rearm);
    r.packet(BENCH_BUFF, bench_buff);
    r.packet(BENCH_SP_REARM, bench_sp_rearm);
    r.packet(BENCH_MATE_REARM, bench_mate_rearm);
    r.packet(BENCH_FORCE, bench_force);
}

/// `bench_force`: the player's next attempt fails (`upgrade.force fail 1` without the command's path).
fn bench_force(ctx: &mut Ctx<'_>, player: PlayerKey, _line: &str) -> Result<(), PacketError> {
    ctx.player_mut(player)
        .ok_or(PacketError::NotNow)?
        .force(world::ForcedOutcome::Fail, 1);
    Ok(())
}

fn bench_mate_rearm(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    bench_rearm(ctx, player, line)?;
    let count = ctx
        .player(player)
        .and_then(world::Player::companions)
        .map_or(0, |c| c.all().len());
    for index in 0..count {
        let Some(companions) = ctx.player_mut(player).map(world::Player::companions_mut) else {
            return Err(PacketError::NotNow);
        };
        let Some(at) = companions.all().get(index).map(world::Companion::at) else {
            continue;
        };
        let Some(record) = companions.get_mut(at).filter(|record| record.in_team) else {
            continue;
        };
        record.hp = BENCH_HP;
        record.mp = BENCH_HP;
        let Some(mate) = record.mate() else {
            continue;
        };
        if let Some(m) = ctx.mate_mut(mate) {
            m.fight.basic_ready = GameTime::ZERO;
            m.fight.skill_ready = GameTime::ZERO;
        }
    }
    Ok(())
}

fn bench_sp_rearm(ctx: &mut Ctx<'_>, player: PlayerKey, _line: &str) -> Result<(), PacketError> {
    let p = ctx.player_mut(player).ok_or(PacketError::NotNow)?;
    p.fight.specialist_ready = None;
    p.fight.specialist_bar = Some(GameTime::ZERO);
    Ok(())
}

fn bench_buff(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let card = line
        .split(' ')
        .nth(1)
        .and_then(|word| word.parse::<u16>().ok())
        .map(ids::CardId::new)
        .ok_or(PacketError::NotNow)?;
    let level = ctx.player(player).map(|p| p.levels.level).ok_or(PacketError::NotNow)?;
    let holder = world::Entity::Player(player);
    ctx.emit(game_api::Event::CardApplied {
        target: holder,
        card,
        caster: Some(holder),
        level,
        while_transformed: false,
        while_companion: false,
    });
    Ok(())
}

fn bench_target(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let vnum = line
        .split(' ')
        .nth(1)
        .and_then(|word| word.parse::<u32>().ok())
        .map(ids::MonsterVnum::new)
        .ok_or(PacketError::NotNow)?;
    let at = ctx
        .player(player)
        .and_then(world::Player::location)
        .ok_or(PacketError::NotNow)?;
    let new = world::NewMonster {
        vnum,
        spawn: None,
        cell: CellPos::new(at.cell.x + 1, at.cell.y),
        direction: 2,
        moves: false,
        hp: BENCH_HP,
        mp: 0,
    };
    ctx.spawn_monster(at.instance, new).map_err(|_| PacketError::NotNow)?;
    Ok(())
}

fn bench_rearm(ctx: &mut Ctx<'_>, player: PlayerKey, _line: &str) -> Result<(), PacketError> {
    let p = ctx.player_mut(player).ok_or(PacketError::NotNow)?;
    p.fight.cooldowns.clear();
    p.fight.cast = None;
    p.fight.dead_since = None;
    p.hp = BENCH_HP;
    let instance = p.instance().ok_or(PacketError::NotNow)?;
    let mut after = None;
    while let Some((key, _)) = ctx.world().next_monster(instance, after) {
        if let Some(m) = ctx.monster_mut(key) {
            m.hp = BENCH_HP;
        }
        after = Some(key);
    }
    Ok(())
}

/// `bench_horde <vnum> <count>`: `count` monsters of `vnum` on random walkable cells of the sender's map, with full HP,
/// standing for no placement and shown to nobody (the bench reads no packets); the map's players get [`BENCH_HP`].
fn bench_horde(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let mut words = line.split(' ').skip(1).map(str::parse::<u32>);
    let (Some(Ok(vnum)), Some(Ok(count))) = (words.next(), words.next()) else {
        return Err(PacketError::NotNow);
    };
    let vnum = ids::MonsterVnum::new(vnum);
    let instance = ctx
        .player(player)
        .and_then(world::Player::instance)
        .ok_or(PacketError::NotNow)?;
    let map = ctx
        .world()
        .instance(instance)
        .map(world::MapInstance::map)
        .ok_or(PacketError::NotNow)?;
    let grid = ctx.view::<BenchReads>().grid(map).ok_or(PacketError::NotNow)?;
    let (hp, mp) = ctx
        .monster_sheet::<BenchReads>(vnum)
        .map(|sheet| (sheet.max_hp, sheet.max_mp))
        .ok_or(PacketError::NotNow)?;
    for _ in 0..count {
        let cell = world::random_walkable_cell(grid, ctx.rng()).ok_or(PacketError::NotNow)?;
        let new = world::NewMonster {
            vnum,
            spawn: None,
            cell,
            direction: 2,
            moves: true,
            hp,
            mp,
        };
        ctx.spawn_monster(instance, new).map_err(|_| PacketError::NotNow)?;
    }
    // The chased do not die: a dead player revives off the map, which then idles out with its horde.
    let chased = ctx.world().instance(instance).map_or(0, |i| i.players().len());
    for n in 0..chased {
        let key = ctx.world().instance(instance).and_then(|i| i.players().get(n).copied());
        if let Some(p) = key.and_then(|key| ctx.player_mut(key)) {
            p.hp = BENCH_HP;
        }
    }
    Ok(())
}

fn bench_mv(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let mut words = line.split(' ').skip(1).map(str::parse::<u16>);
    let (Some(Ok(x)), Some(Ok(y))) = (words.next(), words.next()) else {
        return Err(PacketError::NotNow);
    };
    let speed = words.nth(1).and_then(Result::ok).unwrap_or(0);
    let (instance, character) = ctx
        .player(player)
        .and_then(|p| Some((p.instance()?, p.character())))
        .ok_or(PacketError::NotNow)?;
    ctx.move_player(player, CellPos::new(x, y))
        .map_err(|_| PacketError::NotNow)?;
    ctx.broadcast(
        Audience::MapExcept(instance, player),
        &Moved {
            entity: EntityRef::player(character),
            x,
            y,
            speed: u8::try_from(speed).unwrap_or(u8::MAX),
        },
    );
    Ok(())
}

/// The game's systems plus [`bench_system`].
///
/// # Errors
/// [`RegistryErrors`] when the systems' registrations conflict.
pub fn bench_registry() -> Result<Registry, RegistryErrors> {
    let mut builder: RegistryBuilder = game::builder();
    builder.add(BENCH_SYSTEM, bench_system);
    builder.build()
}

/// The lines the next `Packets` message takes: refilled by [`StepBench::send`] into a warm batch.
#[derive(Debug, Default)]
struct BenchQueue {
    batch: PacketBatch,
}

impl PacketQueues for BenchQueue {
    fn take(&mut self, _: SessionId, batch: &mut PacketBatch) {
        core::mem::swap(&mut self.batch, batch);
    }
}

/// The channel of a [`StepBench`].
pub const BENCH_CHANNEL: ChannelId = ChannelId::new(1);

/// One shard with the game's systems and [`bench_system`], driven step by step as the host drives it (see the module
/// documentation). Its time moves 10 ms per step.
#[derive(Debug)]
pub struct StepBench {
    shard: Shard,
    queue: BenchQueue,
    now: GameTime,
    players: usize,
    /// Whether each save the shard sends is answered as stored in the same step (a database that is up), so a held
    /// answer is released ([`StepBench::upgraders`]); off, saves are dropped unanswered.
    answer_saves: bool,
    /// The saves of a step to answer, kept between steps so warm steps allocate nothing for it.
    saves: Vec<(CharacterId, SessionId, u64)>,
}

impl StepBench {
    /// A shard with `players` players standing on `cell` of `map`, entered and flushed, one save interval later.
    ///
    /// # Errors
    /// [`RegistryErrors`] when the systems' registrations conflict.
    pub fn new(content: Arc<Content>, players: usize, map: MapId, cell: CellPos) -> Result<Self, RegistryErrors> {
        Self::with(content, players, |n| bench_character(n, map, cell))
    }

    /// [`StepBench::new`] with every player knowing the synthetic skills 200 to 203 (for [`SKILL_ON_TARGET`]).
    ///
    /// # Errors
    /// [`RegistryErrors`] when the systems' registrations conflict.
    pub fn fighters(content: Arc<Content>, players: usize, map: MapId, cell: CellPos) -> Result<Self, RegistryErrors> {
        Self::with(content, players, |n| CharacterRecord {
            progress: Box::new(world::ProgressRecord {
                skills: (200..=203).map(ids::SkillVnum::new).collect(),
                ..world::ProgressRecord::default()
            }),
            ..bench_character(n, map, cell)
        })
    }

    /// [`StepBench::fighters`] with every player's pet of the synthetic monster 1 in its team, its HP and MP
    /// [`BENCH_HP`] (no hit kills it): the companion bench, and the AI's ticks with companions among the targets.
    ///
    /// # Errors
    /// [`RegistryErrors`] when the systems' registrations conflict.
    pub fn with_pets(content: Arc<Content>, players: usize, map: MapId, cell: CellPos) -> Result<Self, RegistryErrors> {
        Self::with(content, players, |n| {
            let pet = world::Companion::new(
                world::CompanionRef::pet(0),
                ids::MonsterVnum::new(1),
                1,
                0,
                1000,
                (BENCH_HP, BENCH_HP),
                None,
                true,
                0,
            );
            CharacterRecord {
                progress: Box::new(world::ProgressRecord {
                    skills: (200..=203).map(ids::SkillVnum::new).collect(),
                    companions: vec![pet],
                    ..world::ProgressRecord::default()
                }),
                ..bench_character(n, map, cell)
            }
        })
    }

    /// The `suctl` of player `session`'s first team member on the first monster of its instance (`bench_target`'s):
    /// `None` without either.
    #[must_use]
    pub fn mate_attack_line(&self, session: u64) -> Option<String> {
        let world = self.shard.world();
        let player = world.player(world.player_by_session(SessionId::new(session))?)?;
        let mate = player.companions()?.team_members().find_map(world::Companion::mate)?;
        let instance = player.instance()?;
        let (monster, _) = world.next_monster(instance, None)?;
        let target = world.monster(monster)?.client_id().get();
        Some(format!("suctl 0 1 {} 3 {target}", world.mate(mate)?.client_id().get()))
    }

    /// [`StepBench::new`] with every player wearing a specialist card of `card` (the transform bench).
    ///
    /// # Errors
    /// [`RegistryErrors`] when the systems' registrations conflict.
    pub fn transformers(
        content: Arc<Content>,
        players: usize,
        map: MapId,
        cell: CellPos,
        card: ids::ItemVnum,
    ) -> Result<Self, RegistryErrors> {
        Self::with(content, players, |n| {
            let worn = world::items::ItemInstance::new(ids::ItemInstanceId::new(n), card, 1);
            CharacterRecord {
                items: Box::new(world::items::ItemsSnapshot {
                    items: vec![(world::items::ItemPlace::Worn(ids::EquipSlot::Specialist), worn)],
                    ..world::items::ItemsSnapshot::default()
                }),
                ..bench_character(n, map, cell)
            }
        })
    }

    /// [`StepBench::new`] with every player carrying [`SHOPPER_GOLD`] and one of the town shop's material (item 1200)
    /// in the first slot of its etc pocket (the buy bench, task 7.4: a buy stacks onto it, a sale takes one off).
    ///
    /// # Errors
    /// [`RegistryErrors`] when the systems' registrations conflict.
    pub fn shoppers(content: Arc<Content>, players: usize, map: MapId, cell: CellPos) -> Result<Self, RegistryErrors> {
        Self::with(content, players, |n| {
            let stack = world::items::ItemInstance::new(ids::ItemInstanceId::new(n), ids::ItemVnum::new(1200), 1);
            CharacterRecord {
                items: Box::new(world::items::ItemsSnapshot {
                    items: vec![(world::items::ItemPlace::Pocket(ids::Pocket::Etc, 0), stack)],
                    ..world::items::ItemsSnapshot::default()
                }),
                progress: Box::new(world::ProgressRecord {
                    gold: SHOPPER_GOLD,
                    ..world::ProgressRecord::default()
                }),
                ..bench_character(n, map, cell)
            }
        })
    }

    /// [`StepBench::new`] with every player a [`geared_character`].
    ///
    /// # Errors
    /// [`RegistryErrors`] when the systems' registrations conflict.
    pub fn geared(content: Arc<Content>, players: usize, map: MapId, cell: CellPos) -> Result<Self, RegistryErrors> {
        let records: Vec<CharacterRecord> = (1..=players as u64)
            .map(|n| geared_character(&content, n, map, cell))
            .collect();
        let mut records = records.into_iter();
        Self::with(content, players, move |_| {
            records.next().expect("one record per player")
        })
    }

    /// [`StepBench::new`] for the upgrades (`upgrade_attempt_allocations`): every player is a game master (so
    /// `upgrade.force` would be theirs too) carrying two plain swords in the equipment pocket's
    /// slots 0 and 1 and plenty of every material of the synthetic upgrade table's first row; 10,000,000 gold. Each
    /// save is answered as stored in the step that sends it, so each attempt's held answer is released (D141).
    ///
    /// # Errors
    /// [`RegistryErrors`] when the systems' registrations conflict.
    pub fn upgraders(content: Arc<Content>, players: usize, map: MapId, cell: CellPos) -> Result<Self, RegistryErrors> {
        let mut bench = Self::with(content, players, |n| {
            let base = 3_000_000 + n * 100;
            let item = |k: u64, vnum: u32, amount: u16| {
                ItemInstance::new(ItemInstanceId::new(base + k), ids::ItemVnum::new(vnum), amount)
            };
            let items = vec![
                (ItemPlace::Pocket(Pocket::Equipment, 0), item(0, 1, 1)),
                (ItemPlace::Pocket(Pocket::Equipment, 1), item(1, 1, 1)),
                (ItemPlace::Pocket(Pocket::Main, 0), item(2, 1204, 999)),
                (ItemPlace::Pocket(Pocket::Etc, 0), item(3, 1200, 999)),
                (ItemPlace::Pocket(Pocket::Etc, 1), item(4, 1201, 999)),
            ];
            CharacterRecord {
                items: Box::new(world::items::ItemsSnapshot {
                    items,
                    ..world::items::ItemsSnapshot::default()
                }),
                progress: Box::new(world::ProgressRecord {
                    gold: 10_000_000,
                    ..world::ProgressRecord::default()
                }),
                ..bench_character(n, map, cell)
            }
        })?;
        bench.answer_saves = true;
        Ok(bench)
    }

    /// A shard with `players` players made by `character` (from 1), entered and flushed, one save interval later.
    fn with(
        content: Arc<Content>,
        players: usize,
        mut character: impl FnMut(u64) -> CharacterRecord,
    ) -> Result<Self, RegistryErrors> {
        let config = ShardConfig {
            index: 0,
            channels: vec![BENCH_CHANNEL],
            seed: 1,
            tick_ms: shard::DEFAULT_TICK_MS,
            wall_start_us: 0,
        };
        let mut bench = Self {
            shard: Shard::new(config, content, Arc::new(bench_registry()?)),
            queue: BenchQueue::default(),
            now: GameTime::ZERO,
            players,
            answer_saves: false,
            saves: Vec::with_capacity(players),
        };
        for n in 1..=players as u64 {
            let enter = Inbound::Enter {
                session: SessionId::new(n),
                account: AccountId::new(n),
                role: Role::Player,
                character: character(n),
                save_floor: 0,
                channel: BENCH_CHANNEL,
                region: Region::English,
            };
            bench.shard.handle(enter, bench.now, &mut bench.queue);
            bench.finish_step();
        }
        // Past one save interval: every player's first periodic save fired and was scheduled again, so the timers'
        // tables reached their steady size (the first freed timer slot grows the free list once).
        let world = bench.shard.content().view::<runtime::HostReads>().world();
        let interval = u64::from(world.save_interval_seconds()) * 1000;
        bench.now = bench.now.plus_millis(interval + 1);
        bench.finish_step();
        Ok(bench)
    }

    /// The shard.
    #[must_use]
    pub const fn shard(&self) -> &Shard {
        &self.shard
    }

    /// The shard, to change (a test starts a recording on it).
    pub const fn shard_mut(&mut self) -> &mut Shard {
        &mut self.shard
    }

    /// How many players it holds.
    #[must_use]
    pub const fn players(&self) -> usize {
        self.players
    }

    /// One step: session `session` sent `lines`; the shard takes them, runs what is due, flushes and hands over its
    /// messages. Warm, the bench itself allocates nothing.
    pub fn send(&mut self, session: u64, lines: &[&str]) {
        self.queue.batch.clear();
        for line in lines {
            self.queue.batch.push(line);
        }
        self.now = self.now.plus_millis(10);
        let session = SessionId::new(session);
        self.shard
            .handle(Inbound::Packets { session }, self.now, &mut self.queue);
        self.finish_step();
    }

    /// Lets `ms` pass without a step: what is due runs at the next one. For walkers that would otherwise walk faster
    /// than their speed allows (`docs/spec/world/movement.md` §2.7): one `send` is 10 ms.
    pub fn wait(&mut self, ms: u64) {
        self.now = self.now.plus_millis(ms);
    }

    /// One map tick 100 ms later: what is due runs first (reconciles, timers), then the ticks of the active maps, timed
    /// alone, then the flush. The time of the ticks.
    pub fn tick(&mut self) -> std::time::Duration {
        self.now = self.now.plus_millis(100);
        self.shard.run_reconciles(self.now);
        self.shard.run_due_timers(self.now);
        let started = std::time::Instant::now();
        self.shard.tick_active_maps(self.now);
        let took = started.elapsed();
        self.shard.flush_output(&mut |_| {});
        self.shard.drain_outbound().for_each(drop);
        took
    }

    fn finish_step(&mut self) {
        self.shard.run_reconciles(self.now);
        self.shard.run_due_timers(self.now);
        self.shard.tick_active_maps(self.now);
        self.shard.flush_output(&mut |_| {});
        if !self.answer_saves {
            self.shard.drain_outbound().for_each(drop);
            return;
        }
        self.saves.clear();
        for message in self.shard.drain_outbound() {
            if let shard::Outbound::Save {
                character,
                session,
                version,
                ..
            } = message
            {
                self.saves.push((character, session, version));
            }
        }
        for index in 0..self.saves.len() {
            let (character, session, version) = self.saves[index];
            let done = Inbound::SaveDone {
                character,
                session,
                version,
                result: Ok(shard::Saved::Stored(version)),
            };
            self.shard.handle(done, self.now, &mut self.queue);
        }
        self.shard.flush_output(&mut |_| {});
        self.shard.drain_outbound().for_each(drop);
    }
}

/// The equip path's line: wear the equipment pocket's slot 0 (a [`geared_character`]'s spare main weapon) over the
/// worn main weapon, which goes to the freed slot. Sent again, it swaps them back: each one a `wear` with a swap.
pub const WEAR_SWAP: &str = "wear 0 0";

/// A [`bench_character`] at level 99 wearing a full set (the probe's: both weapons, armour with a shell line and a
/// rune, a jewel with cellon lines, a fairy, two tattoos; `crate::probe::gear`) and carrying a spare of its main
/// weapon, without lines, in the equipment pocket's slot 0 ([`WEAR_SWAP`]).
#[must_use]
pub fn geared_character(content: &Content, n: u64, map: MapId, cell: CellPos) -> CharacterRecord {
    let mut items = crate::probe::gear(content, n);
    let spare = items
        .items
        .iter()
        .find(|(place, _)| *place == ItemPlace::Worn(EquipSlot::MainWeapon))
        .map(|(_, item)| ItemInstance::new(ItemInstanceId::new(2_000_000 + n), item.vnum, 1));
    if let Some(spare) = spare {
        items.items.insert(0, (ItemPlace::Pocket(Pocket::Equipment, 0), spare));
    }
    CharacterRecord {
        class: Class::Adventurer,
        level: 99,
        items: Box::new(items),
        ..bench_character(n, map, cell)
    }
}

/// The gold of [`StepBench::shoppers`]' players: enough for every buy of the bench.
pub const SHOPPER_GOLD: u64 = 100_000_000;

/// A stored character of the benches: level 1, a swordsman, saved once (so the world places it where it says).
#[must_use]
pub fn bench_character(n: u64, map: MapId, cell: CellPos) -> CharacterRecord {
    CharacterRecord {
        id: CharacterId::new(n),
        name: format!("Bench{n}").into(),
        class: Class::Swordsman,
        gender: Gender::Male,
        hair_style: HairStyle::new(0),
        hair_color: HairColor::new(0),
        level: 1,
        job_level: 1,
        hero_level: 0,
        hp: 221,
        mp: 60,
        map,
        cell,
        items: Box::default(),
        progress: Default::default(),
        save_version: 1,
    }
}

/// One hit of the damage pipeline (`rules::combat::hit`), player → monster, with tracing off (`hit_pipeline_*`, phase
/// 5 D102): a level-99 adventurer in the probe's full set ([`crate::probe::gear`]: both weapons, armour, jewel, fairy,
/// two tattoos, shell, rune and cellon lines), against a level-60 monster (its hidden defence on) with defence,
/// resistances and a buff layer, with the first synthetic skill that has effects; rolls drawn from a seeded
/// generator as the shard's are, so crits, procs and the range vary from hit to hit.
pub struct HitBench {
    content: Arc<Content>,
    sheet: rules::stats::StatSheet,
    overlay: rules::combat::Plain,
    effects: Vec<content::effects::Effect>,
    rng: world::Rng,
}

impl HitBench {
    /// The bench on `content` (the synthetic content).
    ///
    /// # Panics
    ///
    /// When the probe's gear does not fit an inventory (it always does on the synthetic content).
    #[must_use]
    pub fn new(content: Arc<Content>) -> Self {
        let inventory = world::items::Inventory::restore(crate::probe::gear(&content, 1)).expect("the probe's gear");
        let mut sheet = rules::stats::StatSheet::new();
        let holder = rules::stats::Holder {
            class: Class::Adventurer,
            level: 99,
        };
        sheet.rebuild(holder, &inventory, &*content);
        let effects = content
            .skills()
            .iter()
            .find(|skill| !skill.effects.is_empty())
            .map(|skill| {
                skill
                    .effects
                    .iter()
                    .flat_map(|slot| slot.decoded.effects().copied())
                    .collect()
            })
            .unwrap_or_default();
        let overlay = rules::combat::Plain::new()
            .bucket(content::effects::Bucket::DefencePct, 10)
            .bucket(content::effects::Bucket::PhysicalTakenAll, -5)
            .bucket(content::effects::Bucket::TotalSoftDefenceAll, -3);
        Self {
            content,
            sheet,
            overlay,
            effects,
            rng: world::Rng::seeded(7),
        }
    }

    /// One hit; its damage.
    pub fn hit(&mut self) -> i32 {
        use content::{AttackKind, Element};
        use rules::combat::{
            Attack, Defence, Fighter, FighterKind, HitContext, Off, Race, Range, SeededRolls, SkillUse,
        };
        let attacker = Fighter::player(&self.sheet, self.sheet.main(), 4000);
        let target = Fighter {
            kind: FighterKind::Monster,
            level: 60,
            race: Some(Race { race: 0, sub: 1 }),
            boss: false,
            element: Element::Water,
            element_rate: 100,
            attack: Attack {
                own: Range { min: 200, max: 260 },
                ..Attack::default()
            },
            defence: Defence {
                total: [180, 170, 150],
                armour: [180, 170, 150],
                upgrade: 3,
                dodge: [120, 120],
                resistances: [10, 20, 0, 5],
            },
            hp: 20_000,
            hp_max: 30_000,
            buffs: 1,
            debuffs: 2,
            states: rules::stats::StateSet::default(),
            layers: [Some(&self.overlay), None],
            weapon: None,
            bar: None,
        };
        let ctx = HitContext {
            attacker,
            target,
            skill: SkillUse {
                skill: None,
                kind: AttackKind::Melee,
                element: Element::Fire,
                basic: false,
                combo: false,
                secondary: false,
                effects: &self.effects,
            },
            distance: 1,
        };
        let rng = &mut self.rng;
        let mut rolls = SeededRolls::new(|bound| rng.below(bound));
        rules::combat::hit(&ctx, self.content.formula(), &mut rolls, &mut Off).damage
    }
}
