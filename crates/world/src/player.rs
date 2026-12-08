//! [`Player`]: a character in the world, one row of the players table.

use crate::companions::Companions;
use crate::effects::Effects;
use crate::fight::Fight;
use crate::instance::MapInstanceId;
use crate::interaction::{ForcedOutcome, Interaction, MAX_FORCED, OpenWindow, TradeSide};
use crate::items::Inventory;
use crate::progress::{GoldRefused, Progress};
use crate::slab::SlabKey;
use crate::specialist::Transformation;
use crate::time::GameTime;
use content::CellPos;
use core::fmt;
use core::num::NonZeroU64;
use ids::{AccountId, ChannelId, CharacterId, Class, Gender, HairColor, HairStyle, MapId};
use ids::{CellonOptionId, EquipSlot, RuneId, ShellOptionId, SkillVnum};
use proto::Codepage;
use rules::stats::{BuffSlot, Gear, Holder, StatSheet, StatsContent, Transformed, Window, WornItem, window};

/// A player of a shard: its row in the players table. Shard-local and never reused: a key kept after the player left
/// misses.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PlayerKey(pub(crate) SlabKey);

impl PlayerKey {
    /// The key of `slot`: for a table rebuilt from a recording, never to forge a key into a live table.
    #[must_use]
    pub const fn from_slab_key(slot: SlabKey) -> Self {
        Self(slot)
    }

    /// Its slot in the players table (a recording's snapshot writes it down).
    #[must_use]
    pub const fn slab_key(self) -> SlabKey {
        self.0
    }
}

impl fmt::Display for PlayerKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "player {}#{}", self.0.index(), self.0.generation())
    }
}

/// A client's session, numbered by the host (`runtime`) when the lobby hands it over; the world addresses its output
/// by it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SessionId(u64);

impl SessionId {
    /// The session with this number.
    #[must_use]
    pub const fn new(number: u64) -> Self {
        Self(number)
    }

    /// Its number.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }
}

impl fmt::Display for SessionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "session {}", self.0)
    }
}

/// What an account may do in the world, lowest first: a role allows everything a lower one does.
///
/// The world's own copy of the stored role (`runtime` converts it), so game crates never see `persistence`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Role {
    /// A player.
    Player,
    /// Moderates chat.
    Moderator,
    /// A game master on probation.
    TrialGameMaster,
    /// A game master.
    GameMaster,
    /// Runs the server.
    Administrator,
}

impl Role {
    /// Whether the role has a game master's rights (a game master on probation has some of them).
    #[must_use]
    pub fn is_game_master(self) -> bool {
        self >= Self::TrialGameMaster
    }
}

/// Where a player stands: a map instance, its map and a cell of the map's grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Location {
    /// The map instance.
    pub instance: MapInstanceId,
    /// The map it is an instance of.
    pub map: MapId,
    /// The cell.
    pub cell: CellPos,
}

/// The last walk the server accepted: the client is expected somewhere between its start and its target, depending
/// on the time since it started (movement, `docs/spec/world/movement.md`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Walk {
    /// Where it started.
    pub from: CellPos,
    /// Where it goes.
    pub to: CellPos,
    /// When it was accepted.
    pub at: GameTime,
    /// When the client is expected on its target: the walk's length at the speed of the time it was accepted.
    pub until: GameTime,
}

/// The direction a player faces when it enters the world: `2`, as the `at` it is sent says, so the others' `in` shows
/// it facing the way its own client draws it.
///
/// Source: reference server, player entity (its direction starts at 2) and `at` generation (always 2).
pub const START_DIRECTION: u8 = 2;

/// A player's flags.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PlayerFlags {
    /// Sitting (`rest`).
    pub sitting: bool,
    /// A game master hidden from the other players.
    pub invisible: bool,
}

/// What the world has saved of a player, and whether it changed since.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SaveState {
    /// The version the player's saves are numbered from: the next snapshot takes the one above. The stored version
    /// (or the takeover's floor) at entry, then each version sent, raised when the host stored a snapshot under a
    /// higher one.
    pub version: u64,
    /// The highest version sent to be saved (the starting version when none was sent yet).
    pub sent: u64,
    /// The highest version sent that the host answered (stored, replaced or failed).
    pub answered: u64,
    /// The version the database confirmed last.
    pub confirmed: u64,
    /// Whether its position changed since the last snapshot (or that snapshot failed).
    pub dirty: bool,
    /// The place the newest snapshot sent holds, else the stored one at entry: a save off a base map keeps it, since
    /// only a base map's place is saved (`docs/spec/world/saves.md`).
    pub saved_at: Option<(MapId, CellPos)>,
    /// The HP and MP the newest snapshot sent holds, else the stored ones at entry: a save writes when they differ
    /// from the player's (`docs/spec/world/saves.md`).
    pub vitals: (u32, u32),
}

impl SaveState {
    /// The newest snapshot sent and not answered yet, if any: what a leave or a channel move waits for when it has
    /// nothing new to save.
    #[must_use]
    pub const fn outstanding(&self) -> Option<u64> {
        if self.sent > self.answered {
            Some(self.sent)
        } else {
            None
        }
    }
}

/// The appearance and progress the client needs to draw a character.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Appearance {
    /// Class.
    pub class: Class,
    /// Gender.
    pub gender: Gender,
    /// Hair style.
    pub hair_style: HairStyle,
    /// Hair colour.
    pub hair_color: HairColor,
}

/// Level, job level and hero level.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Levels {
    /// Level.
    pub level: u8,
    /// Job level.
    pub job: u8,
    /// Hero level (0 until the character becomes a hero).
    pub hero: u8,
}

/// A player's stat sheet and what its client was last shown of it: the stats system's state (plan phase 4, D62).
/// Derived from the player's class, level, worn items and tattoos and from the content: never saved, rebuilt when a
/// source changes (`docs/spec/stats/api.md` §1).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CharacterStats {
    /// The sheet.
    pub sheet: StatSheet,
    /// The window values its client was last sent (`sc`, the maxima of `stat`, the speed of `cond`); `None` until a
    /// map join sent them.
    pub shown: Option<Window>,
}

impl CharacterStats {
    /// The bytes it holds on the heap: the sheet's lists.
    #[must_use]
    pub fn heap_bytes(&self) -> usize {
        self.sheet.heap_bytes()
    }
}

/// A character entering the world, before it has a key: everything [`Player`] holds but its location.
#[derive(Debug)]
pub struct NewPlayer {
    /// The character.
    pub character: CharacterId,
    /// The account playing it.
    pub account: AccountId,
    /// The session.
    pub session: SessionId,
    /// What the account may do.
    pub role: Role,
    /// The channel.
    pub channel: ChannelId,
    /// The codepage of the client's text.
    pub codepage: Codepage,
    /// Its name.
    pub name: Box<str>,
    /// How it looks.
    pub appearance: Appearance,
    /// Its levels.
    pub levels: Levels,
    /// Hit points (current; maximum until stat sheets exist, D29).
    pub hp: u32,
    /// Mana points (current; maximum until stat sheets exist, D29).
    pub mp: u32,
    /// Its speed.
    pub speed: u8,
    /// What it carries and wears, and its tattoos.
    pub items: Inventory,
    /// Its learned skills, quick bar and saved buffs.
    pub progress: Progress,
    /// Its pets and partners.
    pub companions: Companions,
    /// The stored save version.
    pub save_version: u64,
}

/// A character in the world: a small row of IDs and numbers (plan §6); definitions are referred to by ID.
///
/// **Who changes what.** The public fields are the systems' state: what game rules change (its name, looks, levels,
/// points, speed, direction, flags, last walk, last rest), through `game_api::Ctx::player_mut`, and so is its
/// inventory, through [`Player::items_mut`]. The rest is the
/// engine's and is only read outside this crate: its identity (character, account, session, role, channel,
/// codepage), which the world indexes and the host routes by, its save state, which the engine's save and exit
/// sequences keep, and when it last entered a map; the engine changes them through [`crate::World`]
/// ([`crate::World::save_state_mut`], [`crate::World::entered_map`]). The location changes only through the [`crate::World`] functions that keep map
/// instances and players in step (one place where the spatial index will hook in, D19).
#[derive(Debug)]
pub struct Player {
    pub(crate) character: CharacterId,
    pub(crate) account: AccountId,
    pub(crate) session: SessionId,
    pub(crate) role: Role,
    pub(crate) channel: ChannelId,
    pub(crate) codepage: Codepage,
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
    /// Its speed.
    pub speed: u8,
    /// The direction it faces (the client's code); [`START_DIRECTION`] until it turns.
    pub direction: u8,
    /// Its flags.
    pub flags: PlayerFlags,
    /// The last walk the server accepted.
    pub last_walk: Option<Walk>,
    /// How long after its last walk was accepted (`last_walk.at`) the player still owes walking time: the walks
    /// accepted since its walk budget started, each charged its length back to back (`rules::position::WalkBudget`,
    /// `docs/spec/world/movement.md` §2.7). Read only with `last_walk`, so whatever forgets the last walk (a map join,
    /// a teleport, a revive) starts the budget again. Four bytes, in the row's padding.
    pub walk_owed_ms: u32,
    /// When it last sat down or stood up (`rest`), as its milliseconds plus one; `None` until it does
    /// ([`Player::rested_at`]: eight bytes, not sixteen, so the row keeps its budget with the companions' pointer).
    pub(crate) rested: Option<NonZeroU64>,
    /// What it carries and wears, and its tattoos: boxed, so a player row stays small (D62's sheet sits beside it).
    pub(crate) items: Box<Inventory>,
    /// Its stat sheet and what its client was shown of it: the stats system's (boxed: rare to change, read often).
    pub stats: Box<CharacterStats>,
    /// Its learned skills, quick bar and saved buffs (boxed: rare to change).
    pub(crate) progress: Box<Progress>,
    /// Whether its progress changed since the last snapshot (or that snapshot failed).
    pub(crate) progress_changed: bool,
    /// Its state in combat: the combat system's (boxed: a fighting player's lists stay off the row).
    pub fight: Box<Fight>,
    /// Its running buffs: the buffs system's (`docs/spec/combat/buffs.md`); `None` while none runs.
    pub effects: Option<Box<Effects>>,
    /// Its transformation by its worn specialist card: the specialists system's (D107); `None` while untransformed.
    pub specialist: Option<Box<Transformation>>,
    /// Its pets and partners (D117): the companions system's; `None` while it has none. Changed through
    /// [`Player::companions_mut`], which marks them for the next save.
    pub(crate) companions: Option<Box<Companions>>,
    /// What it is in the middle of with the server: the held answer of a durable action (the engine's, D141), the
    /// forced outcomes of its next attempts (D143), the window open (D133). `None` while empty (8 bytes on the row).
    pub(crate) interaction: Option<Box<Interaction>>,
    pub(crate) map_changed_at: GameTime,
    pub(crate) save: SaveState,
    pub(crate) location: Option<Location>,
}

impl Player {
    /// A player of `new`, on no map yet.
    #[must_use]
    pub fn new(new: NewPlayer) -> Self {
        let NewPlayer {
            character,
            account,
            session,
            role,
            channel,
            codepage,
            name,
            appearance,
            levels,
            hp,
            mp,
            speed,
            items,
            progress,
            companions,
            save_version,
        } = new;
        Self {
            character,
            account,
            session,
            role,
            channel,
            codepage,
            name,
            appearance,
            levels,
            hp,
            mp,
            speed,
            direction: START_DIRECTION,
            flags: PlayerFlags::default(),
            last_walk: None,
            walk_owed_ms: 0,
            rested: None,
            items: Box::new(items),
            stats: Box::default(),
            progress: Box::new(progress),
            progress_changed: false,
            fight: Box::default(),
            effects: None,
            specialist: None,
            companions: (!companions.is_empty()).then(|| Box::new(companions)),
            interaction: None,
            map_changed_at: GameTime::ZERO,
            save: SaveState {
                version: save_version,
                sent: save_version,
                answered: save_version,
                confirmed: save_version,
                dirty: false,
                saved_at: None,
                vitals: (hp, mp),
            },
            location: None,
        }
    }

    /// The character: also its ID on the wire.
    #[must_use]
    pub const fn character(&self) -> CharacterId {
        self.character
    }

    /// The account playing it.
    #[must_use]
    pub const fn account(&self) -> AccountId {
        self.account
    }

    /// The session.
    #[must_use]
    pub const fn session(&self) -> SessionId {
        self.session
    }

    /// What the account may do.
    #[must_use]
    pub const fn role(&self) -> Role {
        self.role
    }

    /// The channel.
    #[must_use]
    pub const fn channel(&self) -> ChannelId {
        self.channel
    }

    /// The codepage of the client's text.
    #[must_use]
    pub const fn codepage(&self) -> Codepage {
        self.codepage
    }

    /// When it last entered a map (the portal cooldown counts from it).
    #[must_use]
    pub const fn map_changed_at(&self) -> GameTime {
        self.map_changed_at
    }

    /// The version of its last save sent, and whether it changed since.
    #[must_use]
    pub const fn save(&self) -> SaveState {
        self.save
    }

    /// Where it stands; `None` between two maps (while entering the world or changing maps).
    #[must_use]
    pub const fn location(&self) -> Option<Location> {
        self.location
    }

    /// The map instance it stands on.
    #[must_use]
    pub fn instance(&self) -> Option<MapInstanceId> {
        self.location.map(|location| location.instance)
    }

    /// What it carries and wears, and its tattoos.
    #[must_use]
    pub fn items(&self) -> &Inventory {
        &self.items
    }

    /// What it carries and wears, to change (systems' state, through the moves of [`Inventory`]: each change is
    /// marked for the next save).
    pub fn items_mut(&mut self) -> &mut Inventory {
        &mut self.items
    }

    /// Its learned skills, quick bar and saved buffs.
    #[must_use]
    pub fn progress(&self) -> &Progress {
        &self.progress
    }

    /// Its learned skills, quick bar and saved buffs, to change (the combat system's skills and quick bar, the buffs
    /// system's saved buffs): marks them for the next save.
    pub fn progress_mut(&mut self) -> &mut Progress {
        self.progress_changed = true;
        &mut self.progress
    }

    /// When it last sat down or stood up (`rest`); `None` until it does.
    #[must_use]
    pub fn rested_at(&self) -> Option<GameTime> {
        self.rested.map(|millis| GameTime::from_millis(millis.get() - 1))
    }

    /// Notes that it sat down or stood up at `at` (`None`: never).
    pub fn set_rested_at(&mut self, at: Option<GameTime>) {
        self.rested = at.and_then(|at| NonZeroU64::new(at.as_millis().saturating_add(1)));
    }

    /// Changes its gold by `delta` ([`Progress::change_gold`], D140), against `limit`, logged at `at` with `source` and
    /// `detail`: the one way gold changes. A change marks the progress for the next save; a refusal changes nothing.
    ///
    /// # Errors
    /// [`GoldRefused`].
    pub fn change_gold(
        &mut self,
        delta: i64,
        limit: u64,
        at: GameTime,
        source: &str,
        detail: Option<&str>,
    ) -> Result<u64, GoldRefused> {
        let gold = self.progress.change_gold(delta, limit, at, source, detail)?;
        if delta != 0 {
            self.progress_changed = true;
        }
        Ok(gold)
    }

    /// What it is in the middle of with the server, if anything.
    #[must_use]
    pub fn interaction(&self) -> Option<&Interaction> {
        self.interaction.as_deref()
    }

    /// Whether the answer of a durable action is held for it (D141): it is busy for the economy's actions until the
    /// answer is released.
    #[must_use]
    pub fn is_holding(&self) -> bool {
        self.interaction.as_ref().is_some_and(|i| i.held.is_some())
    }

    /// Forces the outcome of its next `count` attempts (`upgrade.force`, D143), after the ones forced before; at most
    /// [`MAX_FORCED`] attempts per call.
    pub fn force(&mut self, outcome: ForcedOutcome, count: u16) {
        let count = count.min(MAX_FORCED);
        if count == 0 {
            return;
        }
        self.interaction
            .get_or_insert_with(Box::default)
            .forced
            .push_back((outcome, count));
    }

    /// The forced outcome of this attempt, taken from the queue; `None` when none is forced (the attempt draws).
    pub fn take_forced(&mut self) -> Option<ForcedOutcome> {
        let interaction = self.interaction.as_deref_mut()?;
        let (outcome, count) = interaction.forced.front_mut()?;
        let outcome = *outcome;
        *count -= 1;
        if *count == 0 {
            interaction.forced.pop_front();
        }
        self.drop_empty_interaction();
        Some(outcome)
    }

    /// Forgets every forced outcome; how many attempts were forced.
    pub fn clear_forced(&mut self) -> u32 {
        let Some(interaction) = self.interaction.as_deref_mut() else {
            return 0;
        };
        let count = interaction.forced.drain(..).map(|(_, n)| u32::from(n)).sum();
        self.drop_empty_interaction();
        count
    }

    /// The window the server last opened for it (D133), if one is open.
    #[must_use]
    pub fn window(&self) -> Option<&OpenWindow> {
        self.interaction.as_deref().and_then(|i| i.window.as_ref())
    }

    /// Opens `window`: it replaces the one open before (one window at a time, D133).
    pub fn open_window(&mut self, window: OpenWindow) {
        self.interaction.get_or_insert_with(Box::default).window = Some(window);
    }

    /// Closes the window open, if any; whether one was.
    pub fn close_window(&mut self) -> bool {
        let Some(interaction) = self.interaction.as_deref_mut() else {
            return false;
        };
        let was = interaction.window.take().is_some();
        self.drop_empty_interaction();
        was
    }

    /// Whether a recovery potion may be used at `now`: none was used in the last `wait_ms` milliseconds. A stamp
    /// older than that is forgotten (the box dropped once empty).
    pub fn potion_ready(&mut self, now: GameTime, wait_ms: u64) -> bool {
        let Some(interaction) = self.interaction.as_deref_mut() else {
            return true;
        };
        match interaction.potion {
            Some(last) if now < last.plus_millis(wait_ms) => false,
            Some(_) => {
                interaction.potion = None;
                self.drop_empty_interaction();
                true
            }
            None => true,
        }
    }

    /// Notes a recovery potion used at `at`.
    pub fn note_potion(&mut self, at: GameTime) {
        self.interaction.get_or_insert_with(Box::default).potion = Some(at);
    }

    /// The trade it is in, if any (D157, task 8.7).
    #[must_use]
    pub fn trade(&self) -> Option<&TradeSide> {
        self.interaction.as_deref().and_then(Interaction::trade)
    }

    /// Its side of a trade, to change: made empty when it is in none (the trade system's).
    pub fn trade_mut(&mut self) -> &mut TradeSide {
        self.interaction
            .get_or_insert_with(Box::default)
            .trade
            .get_or_insert_with(TradeSide::default)
    }

    /// Ends its trade, if any; what it was.
    pub fn end_trade(&mut self) -> Option<TradeSide> {
        let trade = self.interaction.as_deref_mut()?.trade.take();
        self.drop_empty_interaction();
        trade
    }

    /// Puts back an interaction as a recording holds it (the replay's snapshot).
    pub fn restore_interaction(&mut self, interaction: Interaction) {
        self.interaction = (!interaction.is_empty()).then(|| Box::new(interaction));
    }

    /// Drops the box once nothing is in it.
    pub(crate) fn drop_empty_interaction(&mut self) {
        if self.interaction.as_ref().is_some_and(|i| i.is_empty()) {
            self.interaction = None;
        }
    }

    /// Its pets and partners, if it has any.
    #[must_use]
    pub fn companions(&self) -> Option<&Companions> {
        self.companions.as_deref()
    }

    /// Its pets and partners, to change (the companions system's records, the values other systems keep in them: HP,
    /// experience, ...): marks them for the next save, as its progress. Where its mates stand is the world's
    /// ([`crate::World::spawn_mate`]).
    pub fn companions_mut(&mut self) -> &mut Companions {
        self.progress_changed = true;
        self.companions.get_or_insert_with(Box::default)
    }

    /// The live state of its companion `at` (never saved: [`crate::CompanionLive`]), to change: unlike
    /// [`Player::companions_mut`], it does not mark the companions for the next save, so the ticks that read and clear
    /// it (cooldowns, bars, revivals) leave an idle player unsaved.
    pub fn companion_live_mut(&mut self, at: crate::CompanionRef) -> Option<&mut crate::CompanionLive> {
        self.companions
            .as_deref_mut()?
            .get_mut(at)
            .map(|record| &mut record.live)
    }

    /// Its team order waiting for its bar (never saved: [`crate::TeamDelay`]), to change without marking the companions
    /// for the next save; `None` while it has no companions.
    pub fn team_delay_mut(&mut self) -> Option<&mut Option<crate::TeamDelay>> {
        self.companions.as_deref_mut().map(|companions| &mut companions.delay)
    }

    /// Whether its progress changed since the last snapshot.
    #[must_use]
    pub const fn progress_changed(&self) -> bool {
        self.progress_changed
    }

    /// Refills its daily specialist points to `max` on `day` when they were last refilled before it
    /// ([`crate::PointPool::refill`]);
    /// whether the points changed. A change of the points, or a first refill, marks the progress for the next save; a
    /// later refill of a pool already full keeps its old refill day until then (refilled to the same again at the next
    /// entry). A first refill's day must reach the save even when the points stay: otherwise the next entry takes it
    /// for a first refill again and sets the balance to the maximum of that day, cutting it after a lowered maximum.
    pub fn refill_points(&mut self, day: u32, max: u32) -> bool {
        let mut pool = self.progress.points;
        if !pool.refill(day, max) {
            return false;
        }
        if pool.normal == self.progress.points.normal {
            if self.progress.points.refilled_day == 0 {
                self.progress_changed = true;
            }
            self.progress.points.refilled_day = day;
            return false;
        }
        self.progress_mut().points = pool;
        true
    }

    /// The morph whose quick bar it uses: its transformation's, 0 untransformed (D111).
    #[must_use]
    pub fn quick_morph(&self) -> u16 {
        self.specialist.as_ref().map_or(0, |t| t.morph)
    }

    /// Marks its progress changed (the engine's, after a failed save, or a restored recording).
    pub fn mark_progress_changed(&mut self) {
        self.progress_changed = true;
    }

    /// Rebuilds its stat sheet from its class, level, worn items, tattoos, learned skills and running buffs and `content` (the stats system's view, or
    /// a whole version), and answers the window the sheet gives. Sends nothing and changes nothing else: what the
    /// client is told, and the speed, are the stats system's.
    ///
    /// `family` is its family's attack and defence percent (task 8.5: the social cache's, `World::family_percent`).
    pub fn rebuild_stats(&mut self, content: &dyn StatsContent, family: u8) -> Window {
        let holder = Holder {
            class: self.appearance.class,
            level: self.levels.level,
        };
        let held = Held {
            items: &self.items,
            skills: self.progress.skills(),
            buffs: self.effects.as_deref(),
            specialist: self.specialist.as_deref(),
            family,
        };
        self.stats.sheet.rebuild(holder, &held, content);
        window(&self.stats.sheet)
    }

    /// Rebuilds `sheet` from what the player holds (its items, learned skills and running buffs), as
    /// [`Player::rebuild_stats`] does its own: what a checker compares its sheet with.
    pub fn rebuild_into(&self, sheet: &mut StatSheet, content: &dyn StatsContent, family: u8) {
        let holder = Holder {
            class: self.appearance.class,
            level: self.levels.level,
        };
        let held = Held {
            items: &self.items,
            skills: self.progress.skills(),
            buffs: self.effects.as_deref(),
            specialist: self.specialist.as_deref(),
            family,
        };
        sheet.rebuild(holder, &held, content);
    }

    /// The bytes it holds on the heap: its name, its inventory, its stat sheet, its progress, combat state, buffs,
    /// transformation and companions.
    #[must_use]
    pub fn heap_bytes(&self) -> usize {
        self.name.len()
            + size_of::<Inventory>()
            + self.items.heap_bytes()
            + self.sheet_bytes()
            + size_of::<Progress>()
            + self.progress.heap_bytes()
            + size_of::<Fight>()
            + self.fight.heap_bytes()
            + self
                .effects
                .as_ref()
                .map_or(0, |effects| size_of::<Effects>() + effects.heap_bytes())
            + self.specialist.as_ref().map_or(0, |_| size_of::<Transformation>())
            + self
                .companions
                .as_ref()
                .map_or(0, |companions| size_of::<Companions>() + companions.heap_bytes())
            + self
                .interaction
                .as_ref()
                .map_or(0, |interaction| size_of::<Interaction>() + interaction.heap_bytes())
    }

    /// The bytes its stat sheet takes (its box and the sheet's lists): measured on its own (`stat_sheet_bytes`,
    /// `docs/spec/toolkit/budgets.md`), apart from the entity's.
    #[must_use]
    pub fn sheet_bytes(&self) -> usize {
        size_of::<CharacterStats>() + self.stats.heap_bytes()
    }
}

/// What the sheet reads of a player: its worn items and tattoos, its learned skills (the passive ones count), its
/// running buffs and, transformed, its card (D110).
struct Held<'a> {
    items: &'a Inventory,
    skills: &'a [SkillVnum],
    buffs: Option<&'a Effects>,
    specialist: Option<&'a Transformation>,
    family: u8,
}

impl Gear for Held<'_> {
    fn worn(&self, slot: EquipSlot) -> Option<WornItem> {
        Gear::worn(self.items, slot)
    }

    fn visit_worn(&self, visit: &mut dyn FnMut(EquipSlot, WornItem, &dyn rules::stats::WornLines)) {
        Gear::visit_worn(self.items, visit);
    }

    fn shell_line(&self, slot: EquipSlot, index: usize) -> Option<(ShellOptionId, i32, u8)> {
        Gear::shell_line(self.items, slot, index)
    }

    fn rune_line(&self, slot: EquipSlot, index: usize) -> Option<(RuneId, u8)> {
        Gear::rune_line(self.items, slot, index)
    }

    fn cellon_line(&self, slot: EquipSlot, index: usize) -> Option<(CellonOptionId, i32)> {
        Gear::cellon_line(self.items, slot, index)
    }

    fn tattoo(&self, index: usize) -> Option<(SkillVnum, u8)> {
        Gear::tattoo(self.items, index)
    }

    fn skill(&self, index: usize) -> Option<SkillVnum> {
        self.skills.get(index).copied()
    }

    fn buff(&self, index: usize) -> Option<BuffSlot> {
        self.buffs.and_then(|buffs| buffs.buff(index))
    }

    fn family(&self) -> u8 {
        self.family
    }

    fn transformed(&self) -> Option<Transformed> {
        let transformation = self.specialist?;
        let card = self
            .items
            .worn_in(EquipSlot::Specialist)
            .filter(|card| card.id == transformation.card)?;
        let progress = card.specialist();
        Some(Transformed {
            instance: card.id,
            vnum: card.vnum,
            upgrade: card.upgrade,
            level: progress.level,
            points: progress.points,
            perfection: progress.perfection.values,
        })
    }
}
