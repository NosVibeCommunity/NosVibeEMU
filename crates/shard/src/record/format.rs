//! The file format of a [`Recording`]: UTF-8 text, one item per line, versioned (`docs/spec/toolkit/recorder.md`,
//! "File format"). Text, so a recording can be read, cut down by hand into a test, and diffed in review.
//!
//! ```text
//! nosvibe-recording 13
//! content version=1 maps=4 portals=4 grid_bytes=1512 digest=<hex>
//! shard index=0 seed=1 tick_ms=100 channels=1,2 wall=0
//! snapshot now=1200 rng=<4 hex words> next_tick=- next_pin=1 item_ids=1025+1024 asked=0 item_block=0:- day=20430
//! instance key=0#0 map=1 channel=1 base=1 warm_since=- players=0 next_id=3 free_monsters=- free_npcs=- free_ground=- free_mates=-
//! monster key=0#0 vnum=1 spawn=monster:1 id=1 cell=15,8 spawn_cell=15,8 dir=2 moves=1 hp=290 mp=60 ai=idle next_think=0 next_attack=0 route=- attackers=- maxima=1 skills_ready=0 cast=- mp_regen=0 effects=-
//! npc key=0#0 vnum=2 spawn=npc:2 id=2 cell=16,1 spawn_cell=16,1 dir=0 moves=0 hp=290 mp=60 next_think=0 route=- maxima=1
//! mate key=0#0 owner=1#2 at=pet:0 id=3 cell=13,7 dir=2 sitting=0 effects=- fight=-,-,0,0,0
//! respawn due=31200 spawn=monster:3
//! player key=1#2 session=1 account=1 role=player … vitals=221,221 earned=0,0,0,0,0,0 skills=200,201 quick=- buffs=- progress_changed=0 … effects=- mate_limits=10,3 auto_revive=1,1 team_delay=- companions=1 gold_events=1 held=- forced=- tattoos=-,- items=1 events=0 changed=0 cell=12,6
//! item place=worn:main_weapon id=7 vnum=1 amount=1 rarity=0 upgrade=0 bonus=0,0,0,0,0,0,0 bound=- expires=- lines=0
//! companion at=pet:0 vnum=1 level=6 xp=7 loyalty=1000 hp=100 mp=50 name= team=1 skin=0 live=- revival=-
//! gold_event key=- at=1100 delta=20 balance=20 source=pickup detail=-
//! free players=0#3 instances=-
//! timer save player=0 at=301200
//! events
//! @1250 packets session=1 lines=1
//! | walk 13 6 1 11
//! flush
//! > 1 mv 1 1 13 6 11
//! take
//! < Save { … }
//! @1300 content version=2 digest=<hex> files=1
//! file path=world.toml bytes=<hex>
//! @1300 reconciles
//! end truncated=0
//! ```
//!
//! Fields are `key=value` words. In values, `\` is written `\\`, a space `\s`, a line break `\n`, a carriage return
//! `\r` and any other control character `\u{hex}`; the rest of a `|`, `>` or `<` line keeps its spaces and escapes the
//! others alike.

use super::{
    BuffState, ContentStamp, Event, InstanceState, PinState, PlayerState, PopulationState, Recording, RecordingHeader,
    Snapshot, TimerState, WindowState,
};
use crate::message::{CharacterRecord, CommandCaller, CommandId, Inbound, SaveFailed, Saved};
use content::{CellPos, ChangeSet, ContentVersion};
use content::{Element, ShellGrade};
use core::fmt::{self, Write as _};
use core::str::FromStr;
use game_api::PinKey;
use ids::{
    AccountId, CardId, CellonOptionId, ChannelId, CharacterId, Class, EquipSlot, Gender, HairColor, HairStyle,
    ItemInstanceId, ItemVnum, MapId, MonsterVnum, PartnerPart, Pocket, Rarity, RuneId, ShellOptionId, SkillVnum,
    SpawnId, SpawnKind,
};
use proto::{Codepage, Region};
use world::WindowKind;
use world::items::{
    CellonLine, IdRun, Inventory, ItemBlock, ItemEvent, ItemEventKind, ItemIds, ItemInstance, ItemPlace, ItemsSnapshot,
    Lines as ItemLines, PartnerProgress, PartnerSkill, PendingEvent, Perfection, RarityBonus, RuneLine, RuneLines,
    ShellLine, ShellLines, SpecialistProgress, TATTOO_SLOTS, Tattoo, WallTime,
};
use world::{
    Ai, AiState, Aim, Appearance, Attackers, AutoRevive, BuffRecord, Cast, ClientId, Companion, CompanionBar,
    CompanionKind, CompanionLive, CompanionRef, Cooldown, Earned, Entity, Fight, ForcedOutcome, GameTime, GoldEvent,
    GroundItem, GroundKey, HeldAnswer, Levels, MapInstanceId, Mate, MateFight, MateKey, MateLimits, MateRevival, Medal,
    Monster, MonsterCast, MonsterKey, NewGroundItem, NewMate, NewMonster, NewNpc, Npc, NpcKey, PendingGoldEvent,
    PlayerFlags, PlayerKey, PointPool, Progress, ProgressRecord, QuickEntry, Respawn, Role, SaveState, SavedBuff,
    SessionId, SlabKey, Social, Standing, TeamDelay, TradeItem, TradeSide, Transformation, Walk, path::Route,
};

/// The first word of a recording file.
pub const MAGIC: &str = "nosvibe-recording";

/// The version of the format this build writes and reads.
///
/// 2: the tables' layout (each value's slot and generation, the free slots) and the content's digest.
/// 3: every flush and every take of the shard's messages, empty ones too (`flush`, `take`); nothing after `end`.
/// 4: movement's state (a walk's expected end, the last rest).
/// 5: content commits (`content` with its change set, `reconciles`), the pins and the next pin key, and the digest
/// of live reload (per table, D50).
/// 6: items (D72): each player's and each entering character's items, tattoos and item events waiting to be stored
/// (`item` and `event` lines after its line), the shard's item numbers, and the `item_ids` messages.
/// 7: each player's last saved place (`saved_at`), each shell line's own grade, the tattoo events (`kind=tattoo`,
/// `item=-`), the items blocked from being made with the reload generation (`item_block` in the snapshot, the
/// `item_block` and `item_lift` messages).
/// 8: each map instance's monsters, NPCs and ground items (`monster`, `npc`, `ground` lines after its line), their
/// tables' free slots, its client ID counter (`next_id`) and its respawns due (`respawn` lines).
/// 9: each player's and each entering character's skills, quick bar and saved buffs (`skills`, `quick`, `buffs`), a
/// player's HP and MP last saved (`vitals`) and whether its progress changed (`progress_changed`), the damage each
/// attacker of a monster dealt (`<entity>@<last>:<damage>`); each player's state in combat (`dead`, `asked`, `hurt`,
/// `skilled`, `regen`, `cast`, `cooldowns`; a game master's trace is not recorded) and each monster's skill cooldown
/// (`skills_ready`).
/// 10: each player's and each entering character's experience and gold (`earned`), and the monster that dropped a
/// ground item (`by`); each player's and each monster's running buffs (`effects`: card, caster level, caster, start,
/// end, side effects' start, version, each effect's next tick; the rest comes from the card in the recording's
/// content).
/// 11: each monster's skill being cast (`cast`) and when its MP may next regenerate (`mp_regen`).
/// 12: each player's and each entering character's specialist point pool (`points`) and quick bar slots by morph
/// (`quick` words start with the morph); each player's specialist bar and cooldown (`sp_bar`, `sp_ready`) and its
/// transformation (`transform`); each item's specialist and partner card progress (`sp`, `partner`); the
/// `day_changed` message and the snapshot's day (`day`); a running buff that lasts while its holder
/// stays transformed (`/t` after its next ticks) or while a companion grants it (`/c`, council P6B); each player's and each entering character's companions
/// (`companion` lines after its items and events, counted by `companions`), their limits (`mate_limits`) and a
/// player's team order waiting for its bar (`team_delay`); each map instance's mates (`mate` lines, the table's free
/// slots `free_mates`). Those companion fields came after the format's first writer (batch A of phase 6, released):
/// absent, they read as none and a new character's limits and options.
/// 13: each player's and each entering character's gold events waiting to be stored (`gold_event` lines after its
/// companions, counted by `gold_events`); each player's held answer (`held`: `-`, or `<version>:<delayed>:<hex bytes>`,
/// the version `-` while its save is not sent) and forced outcomes (`forced`: `<outcome>x<count>` words); the timer of
/// a held answer's next save (`timer durable_retry`); `save_done`'s session and its result `stored:<version>`,
/// `superseded` or `failed` (D140, D141, D143); each player's and each entering character's reputation and dignity
/// after its gold (`earned`: `<level xp>,<job xp>,<hero xp>,<gold>,<reputation>,<dignity>`, task 7.4). Each item's
/// lines version 3 values (D145, task 7.5): a shell line's weight (`:<weight>` after its value, absent when 0),
/// `fixed`, `charges`, `res`, `shell_marks`, `rune_marks`, `sp_v3`; absent from a recording of the format's first
/// writer (batch A of phase 7), they read as none.
/// 14 (Phase 8, D154, D157): each player's and each entering character's social state (`social`: options, mute, bazaar
/// medal, family leave) and each player's side of a trade (`trade`); the realm's answers a shard takes (`realm`, its
/// text as `realm::text` writes it); the joint saves and the saves with realm rows among the shard's messages (as their
/// debug text, as every outbound message); each player's social cache (`social_cache`: blacklist, last speaker,
/// family) and the snapshot's last joint save number (`next_joint`), absent from a recording of the format's first
/// writers and read as none and 0 (review R1-15). The realm's own inbox is a recording of its own (`realm::record`).
pub const FORMAT_VERSION: u32 = 14;

/// Why a recording file does not read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FormatError {
    /// The line, from 1 (0: the file as a whole).
    pub line: usize,
    /// What is wrong.
    pub kind: FormatErrorKind,
}

/// What is wrong in a recording file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormatErrorKind {
    /// It does not start with [`MAGIC`].
    NotARecording,
    /// It is of another format version.
    Version(u32),
    /// A line this place does not take.
    UnexpectedLine,
    /// A field is missing.
    Missing(&'static str),
    /// A field's value does not read.
    BadValue(&'static str),
    /// An escape sequence does not read.
    BadEscape,
    /// The file ends before its `end` line.
    Unfinished,
    /// A line after the `end` line (the file must end there).
    AfterEnd,
}

impl fmt::Display for FormatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "recording, line {}: ", self.line)?;
        match self.kind {
            FormatErrorKind::NotARecording => write!(f, "not a recording (no `{MAGIC}` line)"),
            FormatErrorKind::Version(version) => {
                write!(f, "format version {version}; this build reads version {FORMAT_VERSION}")
            }
            FormatErrorKind::UnexpectedLine => f.write_str("a line this place does not take"),
            FormatErrorKind::Missing(field) => write!(f, "field `{field}` is missing"),
            FormatErrorKind::BadValue(field) => write!(f, "field `{field}` does not read"),
            FormatErrorKind::BadEscape => f.write_str("an escape sequence does not read"),
            FormatErrorKind::Unfinished => f.write_str("the file ends before its `end` line"),
            FormatErrorKind::AfterEnd => f.write_str("a line after the `end` line"),
        }
    }
}

impl std::error::Error for FormatError {}

// Writing.

impl Recording {
    /// The recording as the text of its file.
    #[must_use]
    pub fn to_text(&self) -> String {
        let mut out = String::new();
        let _ = self.write_text(&mut out);
        out
    }

    fn write_text(&self, out: &mut String) -> fmt::Result {
        let Recording {
            header,
            snapshot,
            events,
            truncated,
        } = self;
        writeln!(out, "{MAGIC} {FORMAT_VERSION}")?;
        let ContentStamp {
            version,
            maps,
            portals,
            grid_bytes,
            digest,
        } = header.content;
        writeln!(
            out,
            "content version={version} maps={maps} portals={portals} grid_bytes={grid_bytes} digest={digest:016x}"
        )?;
        writeln!(
            out,
            "shard index={} seed={} tick_ms={} channels={} wall={}",
            header.shard,
            header.seed,
            header.tick_ms,
            list(header.channels.iter().map(|c| c.get())),
            header.wall_start_us
        )?;
        let [a, b, c, d] = snapshot.rng;
        writeln!(
            out,
            "snapshot now={} rng={a:x},{b:x},{c:x},{d:x} next_tick={} next_pin={} item_ids={} asked={} item_block={} \
             day={} next_joint={} next_group={} invitations={}",
            snapshot.now.as_millis(),
            optional(snapshot.next_tick.map(GameTime::as_millis)),
            snapshot.next_pin.get(),
            runs_text(snapshot.item_ids.runs()),
            u8::from(snapshot.item_ids.is_requested()),
            item_block_text(&snapshot.item_block),
            snapshot.day,
            snapshot.next_joint,
            snapshot.next_group,
            invitations_text(&snapshot.invitations)
        )?;
        for instance in &snapshot.instances {
            let p = &instance.population;
            writeln!(
                out,
                "instance key={} map={} channel={} base={} warm_since={} players={} next_id={} free_monsters={} \
                 free_npcs={} free_ground={} free_mates={}",
                instance.key,
                instance.map.get(),
                instance.channel.get(),
                u8::from(instance.base),
                optional(instance.warm_since.map(GameTime::as_millis)),
                list(instance.players.iter()),
                p.next_client_id,
                slots(&p.free_monsters),
                slots(&p.free_npcs),
                slots(&p.free_ground),
                slots(&p.free_mates)
            )?;
            write_population(out, p)?;
        }
        for player in &snapshot.players {
            write_player(out, player)?;
        }
        writeln!(
            out,
            "free players={} instances={}",
            slots(&snapshot.free_players),
            slots(&snapshot.free_instances)
        )?;
        for timer in &snapshot.timers {
            match *timer {
                TimerState::Save { player, at } => writeln!(out, "timer save player={player} at={}", at.as_millis())?,
                TimerState::DurableRetry { player, at } => {
                    writeln!(out, "timer durable_retry player={player} at={}", at.as_millis())?;
                }
                TimerState::WindDown { instance, at } => {
                    writeln!(out, "timer wind_down instance={instance} at={}", at.as_millis())?;
                }
            }
        }
        for pin in &snapshot.pins {
            write!(out, "pin key={} system=", pin.key.get())?;
            escape_into(out, &pin.system, true);
            writeln!(out, " since={}", pin.since.as_millis())?;
        }
        out.push_str("events\n");
        for event in events {
            write_event(out, event)?;
        }
        writeln!(out, "end truncated={}", u8::from(*truncated))
    }
}

/// One event as the text of its lines (a replay's divergence shows it).
#[must_use]
pub fn event_text(event: &Event) -> String {
    let mut out = String::new();
    let _ = write_event(&mut out, event);
    out.truncate(out.trim_end().len());
    out
}

fn write_player(out: &mut String, p: &PlayerState) -> fmt::Result {
    write!(
        out,
        "player key={} session={} account={} role={} channel={} codepage={} character={} name=",
        p.key,
        p.session.get(),
        p.account.get(),
        role_name(p.role),
        p.channel.get(),
        codepage_name(p.codepage),
        p.character.get(),
    )?;
    escape_into(out, &p.name, true);
    write!(
        out,
        " class={} gender={} hair_style={} hair_color={} level={} job={} hero={} hp={} mp={} speed={} direction={} \
         sitting={} invisible={} last_walk=",
        p.appearance.class.code(),
        p.appearance.gender.code(),
        p.appearance.hair_style.code(),
        p.appearance.hair_color.code(),
        p.levels.level,
        p.levels.job,
        p.levels.hero,
        p.hp,
        p.mp,
        p.speed,
        p.direction,
        u8::from(p.flags.sitting),
        u8::from(p.flags.invisible),
    )?;
    match p.last_walk {
        Some(walk) => write!(
            out,
            "{},{},{},{},{},{}",
            walk.from.x,
            walk.from.y,
            walk.to.x,
            walk.to.y,
            walk.at.as_millis(),
            walk.until.as_millis()
        )?,
        None => out.push('-'),
    }
    let s = p.save;
    write!(
        out,
        " rested_at={} map_changed_at={} save={},{},{},{},{} saved_at=",
        optional(p.rested_at.map(GameTime::as_millis)),
        p.map_changed_at.as_millis(),
        s.version,
        s.sent,
        s.answered,
        s.confirmed,
        u8::from(s.dirty)
    )?;
    match s.saved_at {
        Some((map, cell)) => write!(out, "{},{},{}", map.get(), cell.x, cell.y)?,
        None => out.push('-'),
    }
    let progress = &p.progress;
    write!(
        out,
        " vitals={},{} earned={} points={} skills={} quick={} buffs={} progress_changed={}",
        s.vitals.0,
        s.vitals.1,
        earned_text(progress.earned, progress.gold(), progress.standing()),
        points_text(progress.points),
        skills_text(progress.skills()),
        quick_text(progress.quick()),
        dashed(
            progress
                .buffs
                .iter()
                .map(|b| format!("{}.{}.{}", b.card.get(), b.level, b.ends.as_millis()))
        ),
        u8::from(p.progress_changed),
    )?;
    let fight = &p.fight;
    write!(
        out,
        " dead={} asked={} hurt={} skilled={} regen={} cast={} cooldowns={}",
        optional(fight.dead_since.map(GameTime::as_millis)),
        u8::from(fight.revive_asked),
        optional(fight.last_damage.map(GameTime::as_millis)),
        optional(fight.last_skill.map(GameTime::as_millis)),
        optional(fight.regen_at.map(GameTime::as_millis)),
        fight.cast.map_or_else(|| "-".to_owned(), cast_text),
        dashed(
            fight
                .cooldowns
                .iter()
                .map(|c| format!("{}.{}.{}", c.skill.get(), c.cast_id, c.ready.as_millis()))
        ),
    )?;
    write!(
        out,
        " sp_bar={} sp_ready={} transform={}",
        optional(fight.specialist_bar.map(GameTime::as_millis)),
        optional(fight.specialist_ready.map(GameTime::as_millis)),
        p.specialist
            .as_ref()
            .map_or_else(|| "-".to_owned(), transformation_text),
    )?;
    write!(
        out,
        " effects={} mate_limits={} auto_revive={} social={} team_delay={} companions={} gold_events={} held=",
        effects_text(&p.effects),
        mate_limits_text(p.progress.mate_limits),
        auto_revive_text(p.progress.auto_revive),
        social_text(p.progress.social()),
        p.team_delay.map_or_else(|| "-".to_owned(), team_delay_text),
        p.companions.len(),
        p.progress.gold_events().len(),
    )?;
    match &p.held {
        Some(held) => {
            write!(out, "{}:{}:", optional(held.version()), u8::from(held.is_delayed()))?;
            hex_into(out, held.bytes());
        }
        None => out.push('-'),
    }
    write!(
        out,
        " forced={}",
        dashed(
            p.forced
                .iter()
                .map(|(outcome, count)| format!("{}x{count}", outcome.name()))
        ),
    )?;
    write!(
        out,
        " window={} potion={} trade={} social_cache={}",
        p.window.map_or_else(|| "-".to_owned(), window_text),
        optional(p.potion.map(GameTime::as_millis)),
        p.trade.as_ref().map_or_else(|| "-".to_owned(), trade_text),
        p.social_cache
            .as_ref()
            .map_or_else(|| "-".to_owned(), social_cache_text),
    )?;
    let items = &p.items;
    write!(
        out,
        " tattoos={} items={} events={} changed={} cell=",
        tattoos_text(items.tattoos()),
        items.len(),
        items.events().len(),
        u8::from(items.is_changed())
    )?;
    match p.cell {
        Some(cell) => writeln!(out, "{},{}", cell.x, cell.y)?,
        None => writeln!(out, "-")?,
    }
    write_items(out, items.items(), items.events())?;
    write_companions(out, &p.companions)?;
    write_gold_events(out, p.progress.gold_events())
}

/// The `gold_event` lines of a player or an entering character, after its companions (format 13).
fn write_gold_events(out: &mut String, events: &[PendingGoldEvent]) -> fmt::Result {
    for pending in events {
        let event = &pending.event;
        write!(
            out,
            "gold_event key={} at={} delta={} balance={} source=",
            pending
                .key
                .map_or_else(|| "-".to_owned(), |(version, seq)| format!("{version}:{seq}")),
            event.at.as_millis(),
            event.delta,
            event.balance,
        )?;
        escape_into(out, &event.source, true);
        out.push_str(" detail=");
        match &event.detail {
            Some(detail) => escape_into(out, detail, true),
            None => out.push('-'),
        }
        out.push('\n');
    }
    Ok(())
}

/// The `gold_event` lines counted by `f`'s `gold_events`.
fn read_gold_events(lines: &mut Lines<'_>, f: &Fields<'_>) -> Result<Vec<PendingGoldEvent>, FormatError> {
    let mut events = Vec::new();
    for _ in 0..f.num::<usize>("gold_events")? {
        let (n, rest) = lines.expect("gold_event")?;
        let g = Fields::new(n, rest);
        let key = g.mapped("key", |v| match v {
            "-" => Some(None),
            v => {
                let (version, seq) = v.split_once(':')?;
                Some(Some((version.parse().ok()?, seq.parse().ok()?)))
            }
        })?;
        let detail = match g.raw("detail")? {
            "-" => None,
            _ => Some(g.text("detail")?.into_boxed_str()),
        };
        events.push(PendingGoldEvent {
            event: GoldEvent {
                at: g.time("at")?,
                delta: g.num("delta")?,
                balance: g.num("balance")?,
                source: g.text("source")?.into_boxed_str(),
                detail,
            },
            key,
        });
    }
    Ok(events)
}

/// A held answer as [`write_player`] writes it (`-`, or `<version>:<delayed>:<hex bytes>`).
fn held_of(text: &str) -> Option<Option<HeldAnswer>> {
    if text == "-" {
        return Some(None);
    }
    let mut parts = text.splitn(3, ':');
    let version = match parts.next()? {
        "-" => None,
        v => Some(v.parse().ok()?),
    };
    let delayed = match parts.next()? {
        "0" => false,
        "1" => true,
        _ => return None,
    };
    let bytes = hex_bytes(parts.next()?)?;
    Some(Some(HeldAnswer::restore(bytes, version, delayed)))
}

/// Forced outcomes as [`write_player`] writes them (`-`, or `<outcome>x<count>` words separated by `,`).
fn forced_of(text: &str) -> Option<Vec<(ForcedOutcome, u16)>> {
    if text == "-" {
        return Some(Vec::new());
    }
    text.split(',')
        .map(|word| {
            let (outcome, count) = word.rsplit_once('x')?;
            Some((ForcedOutcome::parse(outcome)?, count.parse().ok()?))
        })
        .collect()
}

/// An open window as `<kind>.<code>[.<pocket>.<slot>|.<tax>]:<npc>:<version>:<shown>`: kind `shop` (code: the tab,
/// then the tax it was listed with), `npc` or `item`; the NPC `<instance index>.<slot>` or `-`; the recipe shown last
/// as `<item>.<version>` or `-`.
fn window_text(open: WindowState) -> String {
    let window = match open.window {
        WindowKind::Shop { tab, tax } => format!("shop.{tab}.{tax}"),
        WindowKind::Npc { code } => format!("npc.{code}"),
        WindowKind::Item { code, pocket, slot } => format!("item.{code}.{}.{slot}", pocket.code()),
    };
    let npc = open
        .npc
        .map_or_else(|| "-".to_owned(), |(instance, slot)| format!("{instance}.{slot}"));
    let shown = open
        .shown
        .map_or_else(|| "-".to_owned(), |(item, at)| format!("{}.{}", item.get(), at.get()));
    format!("{window}:{npc}:{}:{shown}", open.version.get())
}

fn window_of(text: &str) -> Option<Option<WindowState>> {
    if text == "-" {
        return Some(None);
    }
    let mut parts = text.split(':');
    let mut window = parts.next()?.split('.');
    let window = match (window.next()?, window.next()?.parse().ok()?) {
        ("shop", tab) => WindowKind::Shop {
            tab,
            tax: window.next()?.parse().ok()?,
        },
        ("npc", code) => WindowKind::Npc { code },
        ("item", code) => WindowKind::Item {
            code,
            pocket: Pocket::from_code(window.next()?.parse().ok()?)?,
            slot: window.next()?.parse().ok()?,
        },
        _ => return None,
    };
    let npc = match parts.next()? {
        "-" => None,
        npc => {
            let (instance, slot) = npc.split_once('.')?;
            Some((instance.parse().ok()?, slab_key(slot)?))
        }
    };
    let version = ContentVersion::new(parts.next()?.parse().ok()?);
    let shown = match parts.next()? {
        "-" => None,
        shown => {
            let (item, at) = shown.split_once('.')?;
            Some((ItemVnum::new(item.parse().ok()?), ContentVersion::new(at.parse().ok()?)))
        }
    };
    parts.next().is_none().then_some(Some(WindowState {
        window,
        npc,
        version,
        shown,
    }))
}

/// The `companion` lines of a player or an entering character, after its items and events.
fn write_companions(out: &mut String, companions: &[Companion]) -> fmt::Result {
    for c in companions {
        write!(
            out,
            "companion at={} vnum={} level={} xp={} loyalty={} hp={} mp={} name=",
            companion_ref_text(c.at()),
            c.vnum.get(),
            c.level,
            c.xp,
            c.loyalty,
            c.hp,
            c.mp
        )?;
        // No name is written empty: a companion's name has 1 to 30 characters.
        escape_into(out, c.name.as_deref().unwrap_or(""), true);
        writeln!(
            out,
            " team={} skin={} live={} revival={}",
            u8::from(c.in_team),
            c.skin,
            live_text(&c.live),
            c.live
                .revival
                .map_or_else(|| "-".to_owned(), |r| format!("{}:{}", r.at.as_millis(), r.percent))
        )?;
    }
    Ok(())
}

/// What a companion has only in play (task 6.5): `-` for none, else
/// `<transformed>:<bar>:<card ready>:<skill 0>:<skill 1>:<skill 2>`, a bar `-`, `t<ready>` (transforming) or
/// `l<slot>.<ready>` (learning), each time `-` or milliseconds.
fn live_text(live: &CompanionLive) -> String {
    // A pending revival is written apart (`revival=`).
    let without_revival = CompanionLive { revival: None, ..*live };
    if without_revival == CompanionLive::NEW {
        return "-".to_owned();
    }
    let time = |t: Option<GameTime>| t.map_or_else(|| "-".to_owned(), |t| t.as_millis().to_string());
    let bar = match live.bar {
        None => "-".to_owned(),
        Some(CompanionBar::Transform { ready_at }) => format!("t{}", ready_at.as_millis()),
        Some(CompanionBar::Learn { slot, ready_at }) => format!("l{slot}.{}", ready_at.as_millis()),
    };
    let [s0, s1, s2] = live.skill_ready_at;
    format!(
        "{}:{bar}:{}:{}:{}:{}",
        u8::from(live.transformed),
        time(live.card_ready_at),
        time(s0),
        time(s1),
        time(s2)
    )
}

fn live_of(text: &str) -> Option<CompanionLive> {
    if text == "-" {
        return Some(CompanionLive::NEW);
    }
    let mut parts = text.split(':');
    let time = |t: &str| -> Option<Option<GameTime>> {
        if t == "-" {
            Some(None)
        } else {
            Some(Some(GameTime::from_millis(t.parse().ok()?)))
        }
    };
    let transformed = match parts.next()? {
        "0" => false,
        "1" => true,
        _ => return None,
    };
    let bar = match parts.next()? {
        "-" => None,
        t if t.starts_with('t') => Some(CompanionBar::Transform {
            ready_at: GameTime::from_millis(t.get(1..)?.parse().ok()?),
        }),
        l if l.starts_with('l') => {
            let (slot, ready) = l.get(1..)?.split_once('.')?;
            Some(CompanionBar::Learn {
                slot: slot.parse().ok()?,
                ready_at: GameTime::from_millis(ready.parse().ok()?),
            })
        }
        _ => return None,
    };
    let card_ready_at = time(parts.next()?)?;
    let skill_ready_at = [time(parts.next()?)?, time(parts.next()?)?, time(parts.next()?)?];
    parts.next().is_none().then_some(CompanionLive {
        transformed,
        bar,
        card_ready_at,
        skill_ready_at,
        revival: None,
    })
}

/// The `companion` lines counted by `f`'s `companions` (none without the field: format 12's first writer).
fn read_companions(lines: &mut Lines<'_>, f: &Fields<'_>) -> Result<Vec<Companion>, FormatError> {
    let mut companions = Vec::new();
    let count = if f.has("companions") {
        f.num::<usize>("companions")?
    } else {
        0
    };
    for _ in 0..count {
        let (n, rest) = lines.expect("companion")?;
        let c = Fields::new(n, rest);
        let name = c.text("name")?;
        companions.push(Companion::new(
            c.mapped("at", companion_ref_of)?,
            MonsterVnum::new(c.num("vnum")?),
            c.num("level")?,
            c.num("xp")?,
            c.num("loyalty")?,
            (c.num("hp")?, c.num("mp")?),
            (!name.is_empty()).then(|| name.into_boxed_str()),
            c.flag("team")?,
            c.num("skin")?,
        ));
        if let Some(record) = companions.last_mut() {
            record.live = c.mapped("live", live_of)?;
            record.live.revival = c.mapped_optional("revival", revival_of)?;
        }
    }
    Ok(companions)
}

/// A pending revival, `<at>:<percent>`.
fn revival_of(text: &str) -> Option<MateRevival> {
    let (at, percent) = text.split_once(':')?;
    Some(MateRevival {
        at: GameTime::from_millis(at.parse().ok()?),
        percent: percent.parse().ok()?,
    })
}

/// A mate's fighting times, `<hurt>,<attacked>,<basic ready>,<skill ready>,<regenerates>` (`-` for none).
fn fight_text(f: &MateFight) -> String {
    let time = |at: Option<GameTime>| optional(at.map(|at| at.as_millis()));
    format!(
        "{},{},{},{},{}",
        time(f.hurt_at),
        time(f.attacked_at),
        f.basic_ready.as_millis(),
        f.skill_ready.as_millis(),
        f.regen_at.as_millis()
    )
}

fn fight_of(text: &str) -> Option<MateFight> {
    let mut parts = text.split(',');
    let mut next = || parts.next();
    let time = |word: &str| -> Option<Option<GameTime>> {
        if word == "-" {
            Some(None)
        } else {
            word.parse().ok().map(|ms| Some(GameTime::from_millis(ms)))
        }
    };
    let fight = MateFight {
        hurt_at: time(next()?)?,
        attacked_at: time(next()?)?,
        basic_ready: GameTime::from_millis(next()?.parse().ok()?),
        skill_ready: GameTime::from_millis(next()?.parse().ok()?),
        regen_at: GameTime::from_millis(next()?.parse().ok()?),
    };
    next().is_none().then_some(fight)
}

/// A companion's kind and slot as `<kind>:<slot>`.
fn companion_ref_text(at: CompanionRef) -> String {
    format!("{}:{}", at.kind.name(), at.slot)
}

fn companion_ref_of(text: &str) -> Option<CompanionRef> {
    let (kind, slot) = text.split_once(':')?;
    Some(CompanionRef::new(CompanionKind::from_name(kind)?, slot.parse().ok()?))
}

/// Whether fallen pets and partners come back by a saver, `<pets>,<partners>` (`0` or `1`).
fn auto_revive_text(auto: AutoRevive) -> String {
    format!("{},{}", u8::from(auto.pets), u8::from(auto.partners))
}

fn auto_revive_of(text: &str) -> Option<AutoRevive> {
    let flag = |word: &str| match word {
        "0" => Some(false),
        "1" => Some(true),
        _ => None,
    };
    let (pets, partners) = text.split_once(',')?;
    Some(AutoRevive {
        pets: flag(pets)?,
        partners: flag(partners)?,
    })
}

/// A line's `mate_limits`, a new character's without it (format 12's first writer).
fn mate_limits(f: &Fields<'_>) -> Result<MateLimits, FormatError> {
    if f.has("mate_limits") {
        f.mapped("mate_limits", mate_limits_of)
    } else {
        Ok(MateLimits::NEW)
    }
}

/// A line's `auto_revive`, a new character's without it (format 12's first writer).
fn auto_revive(f: &Fields<'_>) -> Result<AutoRevive, FormatError> {
    if f.has("auto_revive") {
        f.mapped("auto_revive", auto_revive_of)
    } else {
        Ok(AutoRevive::NEW)
    }
}

fn mate_limits_text(limits: MateLimits) -> String {
    format!("{},{}", limits.pets, limits.partners)
}

fn mate_limits_of(text: &str) -> Option<MateLimits> {
    let (pets, partners) = text.split_once(',')?;
    Some(MateLimits {
        pets: pets.parse().ok()?,
        partners: partners.parse().ok()?,
    })
}

/// A team order waiting: `<kind>:<slot>:<summon>:<ready>`.
fn team_delay_text(delay: TeamDelay) -> String {
    format!(
        "{}:{}:{}",
        companion_ref_text(delay.companion),
        u8::from(delay.summon),
        delay.ready_at.as_millis()
    )
}

fn team_delay_of(text: &str) -> Option<Option<TeamDelay>> {
    if text == "-" {
        return Some(None);
    }
    let (rest, ready) = text.rsplit_once(':')?;
    let (at, summon) = rest.rsplit_once(':')?;
    Some(Some(TeamDelay {
        companion: companion_ref_of(at)?,
        summon: match summon {
            "0" => false,
            "1" => true,
            _ => return None,
        },
        ready_at: GameTime::from_millis(ready.parse().ok()?),
    }))
}

/// The `item` lines of `items`, then the `event` lines of `events`.
fn write_items<'a>(
    out: &mut String,
    items: impl Iterator<Item = (ItemPlace, &'a ItemInstance)>,
    events: &[PendingEvent],
) -> fmt::Result {
    for (place, item) in items {
        write_item(out, place, item)?;
    }
    for pending in events {
        write_pending(out, pending)?;
    }
    Ok(())
}

fn write_item(out: &mut String, place: ItemPlace, item: &ItemInstance) -> fmt::Result {
    let b = item.bonus;
    write!(
        out,
        "item place={} id={} vnum={} amount={} rarity={} upgrade={} bonus={},{},{},{},{},{},{} bound={} expires={}",
        place_text(place),
        item.id.get(),
        item.vnum.get(),
        item.amount,
        item.rarity.get(),
        item.upgrade,
        b.min_damage,
        b.max_damage,
        b.hit_rate,
        b.melee_defence,
        b.ranged_defence,
        b.magic_defence,
        b.dodge,
        optional(item.bound.map(CharacterId::get)),
        item.expires_at.map_or_else(|| "-".to_owned(), |at| at.0.to_string()),
    )?;
    let Some(lines) = item.lines.as_deref() else {
        return writeln!(out, " lines=0");
    };
    out.push_str(" lines=1 shell=");
    match &lines.shell {
        Some(shell) => {
            write!(out, "{}", shell.level)?;
            for line in &shell.lines {
                write!(out, ",{}:{}:{}", grade_name(line.grade), line.option.get(), line.value)?;
                if line.weight > 0 {
                    write!(out, ":{}", line.weight)?;
                }
            }
        }
        None => out.push('-'),
    }
    out.push_str(" runes=");
    match &lines.runes {
        Some(runes) => {
            write!(out, "{}", runes.level)?;
            for line in &runes.lines {
                write!(out, ",{}:{}", line.rune.get(), line.tier)?;
            }
        }
        None => out.push('-'),
    }
    out.push_str(" cellons=");
    if lines.cellons.is_empty() {
        out.push('-');
    }
    for (n, line) in lines.cellons.iter().enumerate() {
        if n > 0 {
            out.push(',');
        }
        write!(out, "{}:{}", line.option.get(), line.value)?;
    }
    write!(out, " fairy={} sp=", optional(lines.fairy_rate.map(u64::from)))?;
    match lines.specialist {
        Some(card) => {
            let [a, d, e, h] = card.points;
            write!(out, "{},{},{},{},{},{},{}", card.level, card.xp, a, d, e, h, card.wings)?;
        }
        None => out.push('-'),
    }
    out.push_str(" partner=");
    match lines.partner {
        Some(card) => {
            write!(out, "{}", card.agility)?;
            for slot in card.skills {
                match slot {
                    Some(learned) => write!(out, ",{}:{}", learned.skill.get(), learned.rank)?,
                    None => out.push_str(",-"),
                }
            }
        }
        None => out.push('-'),
    }
    // Lines version 3 (D145): absent from a recording of format 13's first writer, read as none.
    write!(
        out,
        " fixed={} charges={} res={},{},{},{} shell_marks={} rune_marks={} sp_v3=",
        u8::from(lines.fixed),
        optional(lines.charges.map(u64::from)),
        lines.resistances[0],
        lines.resistances[1],
        lines.resistances[2],
        lines.resistances[3],
        lines.shell.as_ref().map_or_else(
            || "-".to_owned(),
            |shell| format!(
                "{},{}",
                shell.last.map_or_else(|| "-".to_owned(), |last| last.to_string()),
                u8::from(shell.solvent_used)
            )
        ),
        lines.runes.as_ref().map_or_else(
            || "-".to_owned(),
            |runes| format!("{},{}", u8::from(runes.ruined), u8::from(runes.solvent_used))
        ),
    )?;
    match lines.specialist {
        Some(card) => {
            write!(
                out,
                "{},{},{}",
                u8::from(card.destroyed),
                card.perfection.count,
                card.gem_element
                    .map_or_else(|| "-".to_owned(), |e| (e as u8).to_string()),
            )?;
            for value in card.perfection.values {
                write!(out, ",{value}")?;
            }
            write!(out, ",{}", card.wings_look)?;
        }
        None => out.push('-'),
    }
    // A converted partner item's original (council P7B U10): absent from earlier format 13 recordings, read as none.
    write!(
        out,
        " orig={}",
        optional(lines.original.map(|vnum| u64::from(vnum.get())))
    )?;
    out.push('\n');
    Ok(())
}

/// A transformation as `<card>.<vnum>.<morph>.<since>.<bar>.<drain at>.<drain ticks>.<skills>`, the skills joined by
/// `:` (`-` for none), a drain not running `-`.
fn transformation_text(t: &Transformation) -> String {
    let skills = t.skills.iter().map(|skill| skill.get().to_string()).collect::<Vec<_>>();
    format!(
        "{}.{}.{}.{}.{}.{}.{}.{}",
        t.card.get(),
        t.vnum.get(),
        t.morph,
        t.since.as_millis(),
        t.bar,
        optional(t.drain_at.map(GameTime::as_millis)),
        t.drain_ticks,
        if skills.is_empty() {
            "-".to_owned()
        } else {
            skills.join(":")
        },
    )
}

fn transformation_of(text: &str) -> Option<Option<Transformation>> {
    if text == "-" {
        return Some(None);
    }
    let mut n = text.split('.');
    let mut t = Transformation::new(
        ItemInstanceId::new(n.next()?.parse().ok()?),
        ItemVnum::new(n.next()?.parse().ok()?),
        n.next()?.parse().ok()?,
        GameTime::from_millis(n.next()?.parse().ok()?),
    );
    t.bar = n.next()?.parse().ok()?;
    t.drain_at = match n.next()? {
        "-" => None,
        at => Some(GameTime::from_millis(at.parse().ok()?)),
    };
    t.drain_ticks = n.next()?.parse().ok()?;
    match n.next()? {
        "-" => {}
        skills => {
            for skill in skills.split(':') {
                if !t.skills.push(SkillVnum::new(skill.parse().ok()?)) {
                    return None;
                }
            }
        }
    }
    n.next().is_none().then_some(Some(t))
}

/// A specialist card's progress as [`write_item`] writes it: `<level>,<xp>,<a>,<d>,<e>,<h>,<wings>`, or `-`.
fn specialist_of(text: &str) -> Option<Option<SpecialistProgress>> {
    if text == "-" {
        return Some(None);
    }
    let mut n = text.split(',');
    let card = SpecialistProgress {
        level: n.next()?.parse().ok()?,
        xp: n.next()?.parse().ok()?,
        points: [
            n.next()?.parse().ok()?,
            n.next()?.parse().ok()?,
            n.next()?.parse().ok()?,
            n.next()?.parse().ok()?,
        ],
        wings: n.next()?.parse().ok()?,
        ..SpecialistProgress::NEW
    };
    n.next().is_none().then_some(Some(card))
}

/// A partner card's progress as [`write_item`] writes it: `<agility>` and each slot's `,<skill>:<rank>` or `,-`, or
/// `-`.
fn partner_of(text: &str) -> Option<Option<PartnerProgress>> {
    if text == "-" {
        return Some(None);
    }
    let mut n = text.split(',');
    let mut card = PartnerProgress {
        agility: n.next()?.parse().ok()?,
        ..PartnerProgress::NEW
    };
    for slot in &mut card.skills {
        *slot = match n.next()? {
            "-" => None,
            word => {
                let (skill, rank) = word.split_once(':')?;
                Some(PartnerSkill {
                    skill: SkillVnum::new(skill.parse().ok()?),
                    rank: rank.parse().ok()?,
                })
            }
        };
    }
    n.next().is_none().then_some(Some(card))
}

fn write_pending(out: &mut String, pending: &PendingEvent) -> fmt::Result {
    let event = &pending.event;
    write!(
        out,
        "event key={} at={} kind={} item={} vnum={} amount={} source=",
        pending
            .key
            .map_or_else(|| "-".to_owned(), |(version, seq)| format!("{version}:{seq}")),
        event.at.as_millis(),
        event.kind.name(),
        optional(event.item.map(ItemInstanceId::get)),
        event.vnum.get(),
        event.amount,
    )?;
    escape_into(out, &event.source, true);
    out.push_str(" detail=");
    match &event.detail {
        Some(detail) => escape_into(out, detail, true),
        None => out.push('-'),
    }
    out.push('\n');
    Ok(())
}

/// A place as `<pocket>:<slot>`, `worn:<slot>` or `partner:<partner slot>:<part>`, by the names of content files.
fn place_text(place: ItemPlace) -> String {
    match place {
        ItemPlace::Pocket(pocket, slot) => format!("{}:{slot}", pocket.name()),
        ItemPlace::Worn(slot) => format!("worn:{}", slot.name()),
        ItemPlace::Partner { mate, part } => format!("partner:{mate}:{}", part.name()),
    }
}

fn place_of(text: &str) -> Option<ItemPlace> {
    let (kind, rest) = text.split_once(':')?;
    if kind == "worn" {
        return Some(ItemPlace::Worn(EquipSlot::from_name(rest)?));
    }
    if kind == "partner" {
        let (mate, part) = rest.split_once(':')?;
        return Some(ItemPlace::Partner {
            mate: mate.parse().ok()?,
            part: PartnerPart::from_name(part)?,
        });
    }
    Some(ItemPlace::Pocket(Pocket::from_name(kind)?, rest.parse().ok()?))
}

const fn grade_name(grade: ShellGrade) -> &'static str {
    match grade {
        ShellGrade::C => "c",
        ShellGrade::B => "b",
        ShellGrade::A => "a",
        ShellGrade::S => "s",
        ShellGrade::Pvp => "pvp",
    }
}

fn grade_of(name: &str) -> Option<ShellGrade> {
    Some(match name {
        "c" => ShellGrade::C,
        "b" => ShellGrade::B,
        "a" => ShellGrade::A,
        "s" => ShellGrade::S,
        "pvp" => ShellGrade::Pvp,
        _ => return None,
    })
}

/// `items` joined by `,`; `-` for none (an empty value would not read as a field).
fn dashed<T: fmt::Display>(items: impl Iterator<Item = T>) -> String {
    let text = list(items);
    if text.is_empty() { "-".to_owned() } else { text }
}

/// Skills as their numbers joined by `,`; `-` for none.
fn skills_text(skills: &[SkillVnum]) -> String {
    dashed(skills.iter().map(|skill| skill.get()))
}

fn skills_of(text: &str) -> Option<Vec<SkillVnum>> {
    if text == "-" {
        return Some(Vec::new());
    }
    text.split(',')
        .map(|word| word.parse().ok().map(SkillVnum::new))
        .collect()
}

/// Quick bar slots as `<morph>.<bar>.<slot>.<kind>.<group>.<value>` joined by `,`; `-` for none.
fn quick_text(quick: &[QuickEntry]) -> String {
    dashed(
        quick
            .iter()
            .map(|q| format!("{}.{}.{}.{}.{}.{}", q.morph, q.bar, q.slot, q.kind, q.group, q.value)),
    )
}

/// A specialist point pool as `<normal>,<additional>,<refilled day>`.
fn points_text(p: PointPool) -> String {
    format!("{},{},{}", p.normal, p.additional, p.refilled_day)
}

fn points_of(text: &str) -> Option<PointPool> {
    let mut n = text.split(',');
    let pool = PointPool {
        normal: n.next()?.parse().ok()?,
        additional: n.next()?.parse().ok()?,
        refilled_day: n.next()?.parse().ok()?,
    };
    n.next().is_none().then_some(pool)
}

/// What a character earned and its standing as `<level xp>,<job xp>,<hero xp>,<gold>,<reputation>,<dignity>`.
fn earned_text(e: Earned, gold: u64, standing: Standing) -> String {
    format!(
        "{},{},{},{gold},{},{}",
        e.level_xp, e.job_xp, e.hero_xp, standing.reputation, standing.dignity
    )
}

fn earned_of(text: &str) -> Option<(Earned, u64, Standing)> {
    let mut n = text.split(',');
    let earned = Earned {
        level_xp: n.next()?.parse().ok()?,
        job_xp: n.next()?.parse().ok()?,
        hero_xp: n.next()?.parse().ok()?,
    };
    let gold = n.next()?.parse().ok()?;
    let standing = Standing {
        reputation: n.next()?.parse().ok()?,
        dignity: n.next()?.parse().ok()?,
    };
    n.next().is_none().then_some((earned, gold, standing))
}

fn quick_of(text: &str) -> Option<Vec<QuickEntry>> {
    if text == "-" {
        return Some(Vec::new());
    }
    text.split(',')
        .map(|word| {
            let mut n = word.split('.');
            let entry = QuickEntry {
                morph: n.next()?.parse().ok()?,
                bar: n.next()?.parse().ok()?,
                slot: n.next()?.parse().ok()?,
                kind: n.next()?.parse().ok()?,
                group: n.next()?.parse().ok()?,
                value: n.next()?.parse().ok()?,
            };
            n.next().is_none().then_some(entry)
        })
        .collect()
}

/// Buffs as `<card>.<level>.<number>` joined by `,` (`-` for none): the number is when it ends, or the time left.
fn buffs_of(text: &str) -> Option<Vec<(CardId, u8, u64)>> {
    if text == "-" {
        return Some(Vec::new());
    }
    text.split(',')
        .map(|word| {
            let mut n = word.split('.');
            let buff = (
                CardId::new(n.next()?.parse().ok()?),
                n.next()?.parse().ok()?,
                n.next()?.parse().ok()?,
            );
            n.next().is_none().then_some(buff)
        })
        .collect()
}

/// The tattoos as `<skill>:<level>` or `-` each.
fn tattoos_text(tattoos: &[Option<Tattoo>; TATTOO_SLOTS]) -> String {
    let mut text = String::new();
    for (n, tattoo) in tattoos.iter().enumerate() {
        if n > 0 {
            text.push(',');
        }
        match tattoo {
            Some(tattoo) => {
                let _ = write!(text, "{}:{}", tattoo.skill.get(), tattoo.level);
            }
            None => text.push('-'),
        }
    }
    text
}

fn tattoos_of(text: &str) -> Option<[Option<Tattoo>; TATTOO_SLOTS]> {
    let mut tattoos = [None; TATTOO_SLOTS];
    let mut words = text.split(',');
    for slot in &mut tattoos {
        let word = words.next()?;
        if word != "-" {
            let (skill, level) = word.split_once(':')?;
            *slot = Some(Tattoo {
                skill: SkillVnum::new(skill.parse().ok()?),
                level: level.parse().ok()?,
            });
        }
    }
    words.next().is_none().then_some(tattoos)
}

/// Runs of item numbers as `<first>+<count>,…`; `-` for none.
fn runs_text<'a>(runs: impl Iterator<Item = &'a IdRun>) -> String {
    let text = list(runs.map(|run| format!("{}+{}", run.first, run.count)));
    if text.is_empty() { "-".to_owned() } else { text }
}

/// Items as `<vnum>,…`; `-` for none.
fn vnums_text(vnums: &[ItemVnum]) -> String {
    if vnums.is_empty() {
        return "-".to_owned();
    }
    list(vnums.iter().map(|vnum| vnum.get()))
}

/// A block as `<generation>:<vnums>` ([`vnums_text`]).
fn item_block_text(block: &ItemBlock) -> String {
    format!("{}:{}", block.generation(), vnums_text(block.vnums()))
}

/// A block as [`item_block_text`] writes it.
fn item_block_of(text: &str) -> Option<ItemBlock> {
    let (generation, vnums) = text.split_once(':')?;
    Some(ItemBlock::restore(
        generation.parse().ok()?,
        vnums_of(vnums)?.into_boxed_slice(),
    ))
}

/// Items as [`vnums_text`] writes them.
fn vnums_of(text: &str) -> Option<Vec<ItemVnum>> {
    if text == "-" {
        return Some(Vec::new());
    }
    text.split(',')
        .map(|word| word.parse().ok().map(ItemVnum::new))
        .collect()
}

fn runs_of(text: &str) -> Option<Vec<IdRun>> {
    if text == "-" {
        return Some(Vec::new());
    }
    text.split(',')
        .map(|word| {
            let (first, count) = word.split_once('+')?;
            Some(IdRun {
                first: first.parse().ok()?,
                count: count.parse().ok()?,
            })
        })
        .collect()
}

fn write_event(out: &mut String, event: &Event) -> fmt::Result {
    match event {
        Event::Message { at, message, lines } => {
            write!(out, "@{} ", at.as_millis())?;
            write_message(out, message, lines)
        }
        Event::Timers { at } => writeln!(out, "@{} timers", at.as_millis()),
        Event::Ticks { at } => writeln!(out, "@{} ticks", at.as_millis()),
        Event::Flush => writeln!(out, "flush"),
        Event::Take => writeln!(out, "take"),
        Event::Output { session, line } => {
            write!(out, "> {} ", session.get())?;
            escape_into(out, line, false);
            out.push('\n');
            Ok(())
        }
        Event::Outbound(text) => {
            out.push_str("< ");
            escape_into(out, text, false);
            out.push('\n');
            Ok(())
        }
        Event::Content {
            at,
            version,
            digest,
            changes,
        } => {
            writeln!(
                out,
                "@{} content version={version} digest={digest:016x} files={}",
                at.as_millis(),
                changes.len()
            )?;
            for (path, bytes) in changes.iter() {
                match bytes {
                    Some(bytes) => {
                        out.push_str("file path=");
                        escape_into(out, path, true);
                        out.push_str(" bytes=");
                        hex_into(out, bytes);
                    }
                    None => {
                        out.push_str("removed path=");
                        escape_into(out, path, true);
                    }
                }
                out.push('\n');
            }
            Ok(())
        }
        Event::Reconciles { at } => writeln!(out, "@{} reconciles", at.as_millis()),
    }
}

/// Appends `bytes` as lowercase hex, two digits a byte (`-` for none: an empty value would not read as a field).
fn hex_into(out: &mut String, bytes: &[u8]) {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    if bytes.is_empty() {
        out.push('-');
        return;
    }
    out.reserve(bytes.len() * 2);
    for &byte in bytes {
        out.push(char::from(DIGITS[usize::from(byte >> 4)]));
        out.push(char::from(DIGITS[usize::from(byte & 0xf)]));
    }
}

/// The bytes of [`hex_into`]'s text.
fn hex_bytes(text: &str) -> Option<Vec<u8>> {
    if text == "-" {
        return Some(Vec::new());
    }
    let digit = |c: u8| match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        _ => None,
    };
    let (pairs, rest) = text.as_bytes().as_chunks::<2>();
    if !rest.is_empty() {
        return None;
    }
    pairs
        .iter()
        .map(|&[high, low]| Some(digit(high)? << 4 | digit(low)?))
        .collect()
}

fn write_message(out: &mut String, message: &Inbound, lines: &[Box<str>]) -> fmt::Result {
    match message {
        Inbound::Enter {
            session,
            account,
            role,
            character,
            save_floor,
            channel,
            region,
        } => {
            write!(
                out,
                "enter session={} account={} role={} save_floor={save_floor} channel={} region={} character={} name=",
                session.get(),
                account.get(),
                role_name(*role),
                channel.get(),
                region.number(),
                character.id.get(),
            )?;
            escape_into(out, &character.name, true);
            writeln!(
                out,
                " class={} gender={} hair_style={} hair_color={} level={} job={} hero={} hp={} mp={} map={} x={} y={} \
                 save_version={} earned={} points={} skills={} quick={} buffs={} mate_limits={} auto_revive={} \
                 social={} companions={} gold_events={} tattoos={} items={} events={}",
                character.class.code(),
                character.gender.code(),
                character.hair_style.code(),
                character.hair_color.code(),
                character.level,
                character.job_level,
                character.hero_level,
                character.hp,
                character.mp,
                character.map.get(),
                character.cell.x,
                character.cell.y,
                character.save_version,
                earned_text(
                    character.progress.earned,
                    character.progress.gold,
                    character.progress.standing
                ),
                points_text(character.progress.points),
                skills_text(&character.progress.skills),
                quick_text(&character.progress.quick),
                dashed(character.progress.buffs.iter().map(|b| format!(
                    "{}.{}.{}",
                    b.card.get(),
                    b.level,
                    b.remaining_ms
                ))),
                mate_limits_text(character.progress.mate_limits),
                auto_revive_text(character.progress.auto_revive),
                social_text(character.progress.social),
                character.progress.companions.len(),
                character.progress.gold_events.len(),
                tattoos_text(&character.items.tattoos),
                character.items.items.len(),
                character.items.events.len(),
            )?;
            let items = &character.items;
            write_items(
                out,
                items.items.iter().map(|(place, item)| (*place, item)),
                &items.events,
            )?;
            write_companions(out, &character.progress.companions)?;
            write_gold_events(out, &character.progress.gold_events)
        }
        Inbound::ItemIds { runs } => writeln!(out, "item_ids runs={}", runs_text(runs.iter())),
        Inbound::ItemBlock { generation, vnums } => {
            writeln!(out, "item_block generation={generation} vnums={}", vnums_text(vnums))
        }
        Inbound::ItemLift { generation } => writeln!(out, "item_lift generation={generation}"),
        Inbound::DayChanged { day } => writeln!(out, "day_changed day={day}"),
        Inbound::Packets { session } => {
            writeln!(out, "packets session={} lines={}", session.get(), lines.len())?;
            for line in lines {
                out.push_str("| ");
                escape_into(out, line, false);
                out.push('\n');
            }
            Ok(())
        }
        Inbound::Exit { session } => writeln!(out, "exit session={}", session.get()),
        Inbound::Command { id, name, args, caller } => {
            let caller = match caller {
                CommandCaller::Operator => "operator".to_owned(),
                CommandCaller::Session(session) => format!("session:{}", session.get()),
            };
            write!(out, "command id={} caller={caller} name=", id.0)?;
            escape_into(out, name, true);
            out.push_str(" args=");
            escape_into(out, args, true);
            out.push('\n');
            Ok(())
        }
        Inbound::SaveDone {
            character,
            session,
            version,
            result,
        } => {
            let result = match result {
                Ok(Saved::Stored(stored)) => format!("stored:{stored}"),
                Ok(Saved::Superseded) => "superseded".to_owned(),
                Err(SaveFailed) => "failed".to_owned(),
            };
            writeln!(
                out,
                "save_done character={} session={} version={version} result={result}",
                character.get(),
                session.get()
            )
        }
        Inbound::Shutdown => writeln!(out, "shutdown"),
        Inbound::Realm(answer) => writeln!(out, "realm {}", realm::text::answer_text(answer)),
        // Never recorded as a message: a commit is an `Event::Content` (its change set, not the version itself).
        Inbound::Commit(_) => Ok(()),
    }
}

// Map instances' entities (format 8).

/// The lines of an instance's monsters, NPCs, ground items and respawns, after its `instance` line.
fn write_population(out: &mut String, p: &PopulationState) -> fmt::Result {
    for (key, m) in &p.monsters {
        writeln!(
            out,
            "monster key={key} vnum={} spawn={} id={} cell={} spawn_cell={} dir={} moves={} hp={} mp={} ai={} \
             next_think={} next_attack={} route={} attackers={} maxima={} skills_ready={} cast={} mp_regen={} effects={}",
            m.vnum.get(),
            spawn_text(m.spawn()),
            m.client_id(),
            cell_text(m.cell()),
            cell_text(m.spawn_cell),
            m.direction,
            u8::from(m.moves),
            m.hp,
            m.mp,
            ai_text(m.ai),
            m.next_think.as_millis(),
            m.next_attack.as_millis(),
            route_text(m.route),
            attackers_text(p.attackers.iter().find(|(slot, _)| slot == key).map(|(_, list)| list)),
            m.maxima_version,
            m.skills_ready.as_millis(),
            m.cast.map_or_else(|| "-".to_owned(), monster_cast_text),
            m.mp_regen_at().as_millis(),
            effects_text(
                p.effects
                    .iter()
                    .find(|(slot, _)| slot == key)
                    .map_or(&[][..], |(_, list)| list.as_slice())
            )
        )?;
    }
    for (key, n) in &p.npcs {
        writeln!(
            out,
            "npc key={key} vnum={} spawn={} id={} cell={} spawn_cell={} dir={} moves={} hp={} mp={} next_think={} \
             route={} maxima={}",
            n.vnum.get(),
            spawn_text(n.spawn()),
            n.client_id(),
            cell_text(n.cell()),
            cell_text(n.spawn_cell),
            n.direction,
            u8::from(n.moves),
            n.hp,
            n.mp,
            n.next_think.as_millis(),
            route_text(n.route),
            n.maxima_version
        )?;
    }
    for (key, g) in &p.ground {
        writeln!(
            out,
            "ground key={key} vnum={} amount={} id={} cell={} owner={} by={} dropped_at={}",
            g.vnum.get(),
            g.amount,
            g.client_id(),
            cell_text(g.cell()),
            optional(g.owner.map(CharacterId::get)),
            optional(g.dropped_by.map(|vnum| u64::from(vnum.get()))),
            g.dropped_at.as_millis()
        )?;
    }
    for (key, m) in &p.mates {
        writeln!(
            out,
            "mate key={key} owner={} at={} id={} cell={} dir={} sitting={} effects={} fight={}",
            m.owner().slab_key(),
            companion_ref_text(m.companion()),
            m.client_id(),
            cell_text(m.cell()),
            m.direction,
            u8::from(m.sitting),
            effects_text(
                p.mate_effects
                    .iter()
                    .find(|(slot, _)| slot == key)
                    .map_or(&[][..], |(_, list)| list.as_slice())
            ),
            fight_text(&m.fight)
        )?;
    }
    for respawn in &p.respawns {
        writeln!(
            out,
            "respawn due={} spawn={}",
            respawn.due.as_millis(),
            spawn_text(Some(respawn.spawn))
        )?;
    }
    Ok(())
}

fn cell_text(cell: CellPos) -> String {
    format!("{},{}", cell.x, cell.y)
}

fn cell_of(text: &str) -> Option<CellPos> {
    let (x, y) = text.split_once(',')?;
    Some(CellPos::new(x.parse().ok()?, y.parse().ok()?))
}

/// A placement as `monster:<n>` or `npc:<n>`; `-` for none.
fn spawn_text(spawn: Option<SpawnId>) -> String {
    spawn.map_or_else(
        || "-".to_owned(),
        |spawn| format!("{}:{}", spawn.kind().name(), spawn.get()),
    )
}

fn spawn_of(text: &str) -> Option<Option<SpawnId>> {
    if text == "-" {
        return Some(None);
    }
    let (kind, number) = text.split_once(':')?;
    let kind = match kind {
        "monster" => SpawnKind::Monster,
        "npc" => SpawnKind::Npc,
        _ => return None,
    };
    Some(Some(SpawnId::new(kind, number.parse().ok()?)))
}

/// An entity as `player:<slot>`, `monster:<instance slot>:<slot>`, `npc:…`, `ground:…`, `mate:…`.
fn entity_text(entity: Entity) -> String {
    match entity {
        Entity::Player(key) => format!("player:{}", key.slab_key()),
        Entity::Monster(key) => format!("monster:{}:{}", key.instance().slab_key(), key.slab_key()),
        Entity::Npc(key) => format!("npc:{}:{}", key.instance().slab_key(), key.slab_key()),
        Entity::Ground(key) => format!("ground:{}:{}", key.instance().slab_key(), key.slab_key()),
        Entity::Mate(key) => format!("mate:{}:{}", key.instance().slab_key(), key.slab_key()),
    }
}

/// A skill being cast: `<skill>@<ends>@<aim>`, the aim `<entity>` (with `/<x>,<y>` for a dash's cell) or
/// `cell/<x>,<y>`.
fn cast_text(cast: Cast) -> String {
    let aim = match cast.aim {
        Aim::Entity { target, dash: None } => entity_text(target),
        Aim::Entity {
            target,
            dash: Some(cell),
        } => format!("{}/{}", entity_text(target), cell_text(cell)),
        Aim::Cell(cell) => format!("cell/{}", cell_text(cell)),
    };
    format!("{}@{}@{aim}", cast.skill.get(), cast.ends.as_millis())
}

fn cast_of(text: &str) -> Option<Cast> {
    let mut parts = text.splitn(3, '@');
    let skill = SkillVnum::new(parts.next()?.parse().ok()?);
    let ends = GameTime::from_millis(parts.next()?.parse().ok()?);
    let aim = parts.next()?;
    let aim = match aim.split_once('/') {
        Some(("cell", cell)) => Aim::Cell(cell_of(cell)?),
        Some((entity, cell)) => Aim::Entity {
            target: entity_of(entity)?,
            dash: Some(cell_of(cell)?),
        },
        None => Aim::Entity {
            target: entity_of(aim)?,
            dash: None,
        },
    };
    Some(Cast { skill, aim, ends })
}

/// A monster's cast as `<skill>@<lands>@self|target`; `-` for none.
fn monster_cast_text(cast: MonsterCast) -> String {
    let aim = if cast.on_self { "self" } else { "target" };
    format!("{}@{}@{aim}", cast.skill.get(), cast.ends().as_millis())
}

fn monster_cast_of(text: &str) -> Option<Option<MonsterCast>> {
    if text == "-" {
        return Some(None);
    }
    let mut parts = text.splitn(3, '@');
    let skill = SkillVnum::new(parts.next()?.parse().ok()?);
    let ends = GameTime::from_millis(parts.next()?.parse().ok()?);
    let on_self = match parts.next()? {
        "self" => true,
        "target" => false,
        _ => return None,
    };
    Some(Some(MonsterCast::new(skill, on_self, ends)))
}

/// Running buffs as `<card>/<level>/<caster>/<started>/<ends>/<side effects>/<version>/<next ticks>[/t|/c]` joined by
/// `,` (each time `-` when none, the next ticks joined by `+`, `~` for a buff without effects, `/t` for one that lasts
/// while its holder stays transformed, `/c` for one that lasts while a companion grants it); `-` for none.
fn effects_text(states: &[BuffState]) -> String {
    let words: Vec<String> = states
        .iter()
        .map(|state| {
            let next: Vec<String> = state
                .next
                .iter()
                .map(|time| optional(time.map(GameTime::as_millis)))
                .collect();
            format!(
                "{}/{}/{}/{}/{}/{}/{}/{}{}",
                state.card.get(),
                state.level,
                state.caster.map_or_else(|| "-".to_owned(), entity_text),
                state.started.as_millis(),
                optional(state.ends.map(GameTime::as_millis)),
                optional(state.side_at.map(GameTime::as_millis)),
                state.version,
                if next.is_empty() {
                    "~".to_owned()
                } else {
                    next.join("+")
                },
                match (state.while_transformed, state.while_companion) {
                    (true, _) => "/t",
                    (false, true) => "/c",
                    (false, false) => "",
                },
            )
        })
        .collect();
    if words.is_empty() {
        "-".to_owned()
    } else {
        words.join(",")
    }
}

fn effects_of(text: &str) -> Option<Vec<BuffState>> {
    if text == "-" {
        return Some(Vec::new());
    }
    let time = |word: &str| -> Option<Option<GameTime>> {
        if word == "-" {
            return Some(None);
        }
        Some(Some(GameTime::from_millis(word.parse().ok()?)))
    };
    text.split(',')
        .map(|word| {
            let mut parts = word.split('/');
            let card = CardId::new(parts.next()?.parse().ok()?);
            let level = parts.next()?.parse().ok()?;
            let caster = match parts.next()? {
                "-" => None,
                entity => Some(entity_of(entity)?),
            };
            let started = GameTime::from_millis(parts.next()?.parse().ok()?);
            let ends = time(parts.next()?)?;
            let side_at = time(parts.next()?)?;
            let version = ContentVersion::new(parts.next()?.parse().ok()?);
            let next = match parts.next()? {
                "~" => Vec::new(),
                ticks => ticks.split('+').map(time).collect::<Option<Vec<_>>>()?,
            };
            let (while_transformed, while_companion) = match parts.next() {
                None => (false, false),
                Some("t") => (true, false),
                Some("c") => (false, true),
                Some(_) => return None,
            };
            parts.next().is_none().then_some(BuffState {
                card,
                level,
                caster,
                started,
                ends,
                side_at,
                version,
                next,
                while_transformed,
                while_companion,
            })
        })
        .collect()
}

/// Cooldowns as `<skill>.<cast id>.<ready>` joined by `,`; `-` for none.
fn cooldowns_of(text: &str) -> Option<Vec<Cooldown>> {
    if text == "-" {
        return Some(Vec::new());
    }
    text.split(',')
        .map(|word| {
            let mut parts = word.split('.');
            let cooldown = Cooldown {
                skill: SkillVnum::new(parts.next()?.parse().ok()?),
                cast_id: parts.next()?.parse().ok()?,
                ready: GameTime::from_millis(parts.next()?.parse().ok()?),
            };
            parts.next().is_none().then_some(cooldown)
        })
        .collect()
}

fn entity_of(text: &str) -> Option<Entity> {
    let (kind, rest) = text.split_once(':')?;
    if kind == "player" {
        return Some(Entity::Player(PlayerKey::from_slab_key(slab_key(rest)?)));
    }
    let (instance, slot) = rest.split_once(':')?;
    let (instance, slot) = (MapInstanceId::from_slab_key(slab_key(instance)?), slab_key(slot)?);
    Some(match kind {
        "monster" => Entity::Monster(MonsterKey::from_parts(instance, slot)),
        "npc" => Entity::Npc(NpcKey::from_parts(instance, slot)),
        "ground" => Entity::Ground(GroundKey::from_parts(instance, slot)),
        "mate" => Entity::Mate(MateKey::from_parts(instance, slot)),
        _ => return None,
    })
}

/// An AI state as `idle`, `chasing:<until>:<entity>`, `attacking:<until>:<entity>` or `returning:<blocked>`.
fn ai_text(ai: AiState) -> String {
    match ai {
        AiState::Idle => "idle".to_owned(),
        AiState::Chasing { target, until } => format!("chasing:{}:{}", until.as_millis(), entity_text(target)),
        AiState::Attacking { target, until } => format!("attacking:{}:{}", until.as_millis(), entity_text(target)),
        AiState::Returning { blocked } => format!("returning:{blocked}"),
    }
}

fn ai_of(text: &str) -> Option<AiState> {
    if text == "idle" {
        return Some(AiState::Idle);
    }
    let (state, rest) = text.split_once(':')?;
    let engaged = |rest: &str| -> Option<(Entity, GameTime)> {
        let (until, target) = rest.split_once(':')?;
        Some((entity_of(target)?, GameTime::from_millis(until.parse().ok()?)))
    };
    Some(match state {
        "chasing" => {
            let (target, until) = engaged(rest)?;
            AiState::Chasing { target, until }
        }
        "attacking" => {
            let (target, until) = engaged(rest)?;
            AiState::Attacking { target, until }
        }
        "returning" => AiState::Returning {
            blocked: rest.parse().ok()?,
        },
        _ => return None,
    })
}

/// A monster's attackers as `<entity>@<last>` joined by `,`, in their order; `-` for none.
fn attackers_text(list: Option<&Attackers>) -> String {
    let Some(list) = list.filter(|list| !list.is_empty()) else {
        return "-".to_owned();
    };
    let words: Vec<String> = list
        .as_slice()
        .iter()
        .map(|attacker| {
            format!(
                "{}@{}:{}",
                entity_text(attacker.entity),
                attacker.last.as_millis(),
                attacker.damage
            )
        })
        .collect();
    words.join(",")
}

fn attackers_of(text: &str) -> Option<Attackers> {
    let mut list = Attackers::default();
    if text == "-" {
        return Some(list);
    }
    for word in text.split(',') {
        let (entity, rest) = word.split_once('@')?;
        let (last, damage) = rest.split_once(':')?;
        let entity = entity_of(entity)?;
        // Each entity once, at most `ATTACKERS`: a list written otherwise is refused, not merged.
        if list.as_slice().iter().any(|known| known.entity == entity) || list.as_slice().len() >= world::ATTACKERS {
            return None;
        }
        list.note_damage(entity, GameTime::from_millis(last.parse().ok()?), damage.parse().ok()?);
    }
    Some(list)
}

/// A route as `<steps>:<packed steps in hex>:<goal>`; `-` for none.
fn route_text(route: Route) -> String {
    if route == Route::NONE {
        return "-".to_owned();
    }
    let (steps, len, goal) = route.parts();
    format!("{len}:{steps:x}:{}", cell_text(goal))
}

fn route_of(text: &str) -> Option<Route> {
    if text == "-" {
        return Some(Route::NONE);
    }
    let mut parts = text.splitn(3, ':');
    let len = parts.next()?.parse().ok()?;
    let steps = u64::from_str_radix(parts.next()?, 16).ok()?;
    Route::from_parts(steps, len, cell_of(parts.next()?)?)
}

/// The lines after an `instance` line: its monsters, NPCs, ground items and respawns.
fn read_population(lines: &mut Lines<'_>, population: &mut PopulationState) -> Result<(), FormatError> {
    while lines.peek_starts_with("monster") {
        let (n, rest) = lines.expect("monster")?;
        let f = Fields::new(n, rest);
        let new = NewMonster {
            vnum: MonsterVnum::new(f.num("vnum")?),
            spawn: f.mapped("spawn", spawn_of)?,
            cell: f.mapped("spawn_cell", cell_of)?,
            direction: f.num("dir")?,
            moves: f.flag("moves")?,
            hp: f.num("hp")?,
            mp: f.num("mp")?,
        };
        let ai = Ai {
            state: f.mapped("ai", ai_of)?,
            next_think: f.time("next_think")?,
            next_attack: f.time("next_attack")?,
            route: f.mapped("route", route_of)?,
        };
        let mut monster = Monster::restored(new, ClientId::new(f.num("id")?), f.mapped("cell", cell_of)?, ai);
        monster.maxima_version = ContentVersion::new(f.num("maxima")?);
        monster.skills_ready = f.time("skills_ready")?;
        monster.cast = f.mapped("cast", monster_cast_of)?;
        monster.set_mp_regen_at(f.time("mp_regen")?);
        let key = f.key("key")?;
        let attackers = f.mapped("attackers", attackers_of)?;
        if !attackers.is_empty() {
            population.attackers.push((key, attackers));
        }
        let effects = f.mapped("effects", effects_of)?;
        if !effects.is_empty() {
            population.effects.push((key, effects));
        }
        population.monsters.push((key, monster));
    }
    while lines.peek_starts_with("npc") {
        let (n, rest) = lines.expect("npc")?;
        let f = Fields::new(n, rest);
        let new = NewNpc {
            vnum: MonsterVnum::new(f.num("vnum")?),
            spawn: f.mapped("spawn", spawn_of)?,
            cell: f.mapped("spawn_cell", cell_of)?,
            direction: f.num("dir")?,
            moves: f.flag("moves")?,
            hp: f.num("hp")?,
            mp: f.num("mp")?,
        };
        let mut npc = Npc::restored(
            new,
            ClientId::new(f.num("id")?),
            f.mapped("cell", cell_of)?,
            f.time("next_think")?,
            f.mapped("route", route_of)?,
        );
        npc.maxima_version = ContentVersion::new(f.num("maxima")?);
        population.npcs.push((f.key("key")?, npc));
    }
    while lines.peek_starts_with("ground") {
        let (n, rest) = lines.expect("ground")?;
        let f = Fields::new(n, rest);
        let new = NewGroundItem {
            vnum: ItemVnum::new(f.num("vnum")?),
            amount: f.num("amount")?,
            cell: f.mapped("cell", cell_of)?,
            owner: f.optional("owner")?.map(CharacterId::new),
            dropped_by: f
                .optional("by")?
                .map(|vnum: u64| u32::try_from(vnum).map(MonsterVnum::new))
                .transpose()
                .map_err(|_| f.error(FormatErrorKind::BadValue("by")))?,
        };
        let item = GroundItem::restored(new, ClientId::new(f.num("id")?), f.time("dropped_at")?);
        population.ground.push((f.key("key")?, item));
    }
    while lines.peek_starts_with("mate") {
        let (n, rest) = lines.expect("mate")?;
        let f = Fields::new(n, rest);
        let new = NewMate {
            owner: PlayerKey::from_slab_key(f.key("owner")?),
            companion: f.mapped("at", companion_ref_of)?,
            cell: f.mapped("cell", cell_of)?,
            direction: f.num("dir")?,
        };
        let mate = Mate::restored(
            new,
            ClientId::new(f.num("id")?),
            f.flag("sitting")?,
            None,
            f.mapped("fight", fight_of)?,
        );
        let key = f.key("key")?;
        let effects = f.mapped("effects", effects_of)?;
        if !effects.is_empty() {
            population.mate_effects.push((key, effects));
        }
        population.mates.push((key, mate));
    }
    while lines.peek_starts_with("respawn") {
        let (n, rest) = lines.expect("respawn")?;
        let f = Fields::new(n, rest);
        let spawn = f
            .mapped("spawn", spawn_of)?
            .ok_or_else(|| f.error(FormatErrorKind::BadValue("spawn")))?;
        population.respawns.push(Respawn {
            due: f.time("due")?,
            spawn,
        });
    }
    Ok(())
}

fn list<T: fmt::Display>(items: impl Iterator<Item = T>) -> String {
    let mut text = String::new();
    for (n, item) in items.enumerate() {
        if n > 0 {
            text.push(',');
        }
        let _ = write!(text, "{item}");
    }
    text
}

/// Table slots as `<slot>#<generation>,…`; `-` for none (an empty value would not read as a field).
fn slots(keys: &[SlabKey]) -> String {
    if keys.is_empty() {
        "-".to_owned()
    } else {
        list(keys.iter())
    }
}

fn optional(value: Option<u64>) -> String {
    value.map_or_else(|| "-".to_owned(), |v| v.to_string())
}

const fn role_name(role: Role) -> &'static str {
    match role {
        Role::Player => "player",
        Role::Moderator => "moderator",
        Role::TrialGameMaster => "trial-gm",
        Role::GameMaster => "gm",
        Role::Administrator => "admin",
    }
}

fn role_of(name: &str) -> Option<Role> {
    Some(match name {
        "player" => Role::Player,
        "moderator" => Role::Moderator,
        "trial-gm" => Role::TrialGameMaster,
        "gm" => Role::GameMaster,
        "admin" => Role::Administrator,
        _ => return None,
    })
}

const fn codepage_name(codepage: Codepage) -> &'static str {
    match codepage {
        Codepage::Windows1250 => "1250",
        Codepage::Windows1251 => "1251",
        Codepage::Windows1252 => "1252",
        Codepage::Windows1254 => "1254",
    }
}

fn codepage_of(name: &str) -> Option<Codepage> {
    Some(match name {
        "1250" => Codepage::Windows1250,
        "1251" => Codepage::Windows1251,
        "1252" => Codepage::Windows1252,
        "1254" => Codepage::Windows1254,
        _ => return None,
    })
}

/// Appends `text` escaped (see the module documentation); `space` escapes spaces too (a field's value).
fn escape_into(out: &mut String, text: &str, space: bool) {
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            ' ' if space => out.push_str("\\s"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            c if c.is_control() => {
                let _ = write!(out, "\\u{{{:x}}}", u32::from(c));
            }
            c => out.push(c),
        }
    }
}

fn slab_key(word: &str) -> Option<SlabKey> {
    let (index, generation) = word.split_once('#')?;
    Some(SlabKey::new(index.parse().ok()?, generation.parse().ok()?))
}

fn unescape(text: &str) -> Option<String> {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next()? {
            '\\' => out.push('\\'),
            's' => out.push(' '),
            'n' => out.push('\n'),
            'r' => out.push('\r'),
            'u' => {
                if chars.next()? != '{' {
                    return None;
                }
                let mut hex = String::new();
                loop {
                    match chars.next()? {
                        '}' => break,
                        digit => hex.push(digit),
                    }
                }
                out.push(char::from_u32(u32::from_str_radix(&hex, 16).ok()?)?);
            }
            _ => return None,
        }
    }
    Some(out)
}

// Reading.

/// The `key=value` words of a line.
struct Fields<'a> {
    line: usize,
    words: Vec<(&'a str, &'a str)>,
}

impl<'a> Fields<'a> {
    fn new(line: usize, text: &'a str) -> Self {
        let words = text
            .split(' ')
            .filter(|word| !word.is_empty())
            .filter_map(|word| word.split_once('='))
            .collect();
        Self { line, words }
    }

    fn error(&self, kind: FormatErrorKind) -> FormatError {
        FormatError { line: self.line, kind }
    }

    fn raw(&self, key: &'static str) -> Result<&'a str, FormatError> {
        self.words
            .iter()
            .find(|(name, _)| *name == key)
            .map(|(_, value)| *value)
            .ok_or_else(|| self.error(FormatErrorKind::Missing(key)))
    }

    /// Whether the line has `key`: a field format 12 added in task 6.4 is absent from a recording of the format's first
    /// writer (batch A of phase 6), and reads as its default.
    fn has(&self, key: &'static str) -> bool {
        self.words.iter().any(|(name, _)| *name == key)
    }

    fn text(&self, key: &'static str) -> Result<String, FormatError> {
        unescape(self.raw(key)?).ok_or_else(|| self.error(FormatErrorKind::BadEscape))
    }

    fn num<T: FromStr>(&self, key: &'static str) -> Result<T, FormatError> {
        self.raw(key)?
            .parse()
            .map_err(|_| self.error(FormatErrorKind::BadValue(key)))
    }

    fn optional(&self, key: &'static str) -> Result<Option<u64>, FormatError> {
        match self.raw(key)? {
            "-" => Ok(None),
            _ => self.num(key).map(Some),
        }
    }

    fn flag(&self, key: &'static str) -> Result<bool, FormatError> {
        match self.raw(key)? {
            "0" => Ok(false),
            "1" => Ok(true),
            _ => Err(self.error(FormatErrorKind::BadValue(key))),
        }
    }

    fn time(&self, key: &'static str) -> Result<GameTime, FormatError> {
        self.num(key).map(GameTime::from_millis)
    }

    /// A comma-separated list of numbers (empty for none).
    fn numbers<T: FromStr>(&self, key: &'static str) -> Result<Vec<T>, FormatError> {
        let raw = self.raw(key)?;
        if raw.is_empty() {
            return Ok(Vec::new());
        }
        raw.split(',')
            .map(|n| n.parse().map_err(|_| self.error(FormatErrorKind::BadValue(key))))
            .collect()
    }

    /// A table slot, `<slot>#<generation>`.
    fn key(&self, key: &'static str) -> Result<SlabKey, FormatError> {
        self.mapped(key, slab_key)
    }

    /// Table slots as [`slots`] writes them.
    fn keys(&self, key: &'static str) -> Result<Vec<SlabKey>, FormatError> {
        match self.raw(key)? {
            "-" => Ok(Vec::new()),
            raw => raw
                .split(',')
                .map(|word| slab_key(word).ok_or_else(|| self.error(FormatErrorKind::BadValue(key))))
                .collect(),
        }
    }

    fn mapped<T>(&self, key: &'static str, map: impl FnOnce(&str) -> Option<T>) -> Result<T, FormatError> {
        map(self.raw(key)?).ok_or_else(|| self.error(FormatErrorKind::BadValue(key)))
    }

    /// A value `map` reads, or `-` for none.
    fn mapped_optional<T>(
        &self,
        key: &'static str,
        map: impl FnOnce(&str) -> Option<T>,
    ) -> Result<Option<T>, FormatError> {
        match self.raw(key)? {
            "-" => Ok(None),
            raw => map(raw)
                .map(Some)
                .ok_or_else(|| self.error(FormatErrorKind::BadValue(key))),
        }
    }

    fn character(&self, id: &'static str) -> Result<(CharacterId, Box<str>, Appearance, Levels), FormatError> {
        let appearance = Appearance {
            class: self.mapped("class", |v| Class::from_code(v.parse().ok()?))?,
            gender: self.mapped("gender", |v| Gender::from_code(v.parse().ok()?))?,
            hair_style: HairStyle::new(self.num("hair_style")?),
            hair_color: HairColor::new(self.num("hair_color")?),
        };
        let levels = Levels {
            level: self.num("level")?,
            job: self.num("job")?,
            hero: self.num("hero")?,
        };
        Ok((
            CharacterId::new(self.num(id)?),
            self.text("name")?.into_boxed_str(),
            appearance,
            levels,
        ))
    }
}

/// The lines of a file, numbered from 1.
struct Lines<'a> {
    lines: core::iter::Peekable<core::iter::Enumerate<core::str::Lines<'a>>>,
}

impl<'a> Lines<'a> {
    fn next(&mut self) -> Result<(usize, &'a str), FormatError> {
        self.lines.next().map(|(n, line)| (n + 1, line)).ok_or(FormatError {
            line: 0,
            kind: FormatErrorKind::Unfinished,
        })
    }

    /// The next line, which must start with `word` and a space (or be `word`); its rest.
    fn expect(&mut self, word: &str) -> Result<(usize, &'a str), FormatError> {
        let (n, line) = self.next()?;
        match line.strip_prefix(word) {
            Some(rest) if rest.is_empty() || rest.starts_with(' ') => Ok((n, rest.trim_start())),
            _ => Err(FormatError {
                line: n,
                kind: FormatErrorKind::UnexpectedLine,
            }),
        }
    }

    fn peek_starts_with(&mut self, word: &str) -> bool {
        self.lines
            .peek()
            .is_some_and(|(_, line)| line.strip_prefix(word).is_some_and(|rest| rest.starts_with(' ')))
    }
}

impl Recording {
    /// Reads a recording from the text of its file.
    ///
    /// # Errors
    /// [`FormatError`] with the line and what is wrong.
    pub fn from_text(text: &str) -> Result<Self, FormatError> {
        let mut lines = Lines {
            lines: text.lines().enumerate().peekable(),
        };
        let (n, version) = lines.expect(MAGIC).map_err(|_| FormatError {
            line: 1,
            kind: FormatErrorKind::NotARecording,
        })?;
        let version: u32 = version.parse().map_err(|_| FormatError {
            line: n,
            kind: FormatErrorKind::NotARecording,
        })?;
        if version != FORMAT_VERSION {
            return Err(FormatError {
                line: n,
                kind: FormatErrorKind::Version(version),
            });
        }
        let (n, rest) = lines.expect("content")?;
        let f = Fields::new(n, rest);
        let content = ContentStamp {
            version: f.num("version")?,
            maps: f.num("maps")?,
            portals: f.num("portals")?,
            grid_bytes: f.num("grid_bytes")?,
            digest: f.mapped("digest", |v| u64::from_str_radix(v, 16).ok())?,
        };
        let (n, rest) = lines.expect("shard")?;
        let f = Fields::new(n, rest);
        let header = RecordingHeader {
            content,
            shard: f.num("index")?,
            channels: f.numbers::<u8>("channels")?.into_iter().map(ChannelId::new).collect(),
            seed: f.num("seed")?,
            tick_ms: f.num("tick_ms")?,
            wall_start_us: if f.has("wall") { f.num("wall")? } else { 0 },
        };
        let snapshot = read_snapshot(&mut lines)?;
        lines.expect("events")?;
        let mut events = Vec::new();
        loop {
            let (n, line) = lines.next()?;
            if let Some(rest) = line.strip_prefix("end ") {
                let truncated = Fields::new(n, rest).flag("truncated")?;
                // The file ends with its footer: a line after it (two recordings pasted together, an edit below
                // the end) would otherwise be dropped without a word.
                if let Some((after, _)) = lines.lines.next() {
                    return Err(FormatError {
                        line: after + 1,
                        kind: FormatErrorKind::AfterEnd,
                    });
                }
                return Ok(Self {
                    header,
                    snapshot,
                    events,
                    truncated,
                });
            }
            events.push(read_event(&mut lines, n, line)?);
        }
    }
}

fn read_snapshot(lines: &mut Lines<'_>) -> Result<Snapshot, FormatError> {
    let (n, rest) = lines.expect("snapshot")?;
    let f = Fields::new(n, rest);
    let rng: Vec<u64> = f
        .raw("rng")?
        .split(',')
        .map(|word| u64::from_str_radix(word, 16))
        .collect::<Result<_, _>>()
        .map_err(|_| f.error(FormatErrorKind::BadValue("rng")))?;
    let rng: [u64; 4] = rng.try_into().map_err(|_| f.error(FormatErrorKind::BadValue("rng")))?;
    let mut snapshot = Snapshot {
        now: f.time("now")?,
        rng,
        next_tick: f.optional("next_tick")?.map(GameTime::from_millis),
        instances: Vec::new(),
        players: Vec::new(),
        free_players: Vec::new(),
        free_instances: Vec::new(),
        timers: Vec::new(),
        pins: Vec::new(),
        next_pin: PinKey::new(f.num("next_pin")?),
        item_ids: ItemIds::restore(f.mapped("item_ids", runs_of)?, f.flag("asked")?),
        item_block: f.mapped("item_block", item_block_of)?,
        day: f.num("day")?,
        // Absent from a recording of format 14's first writer (task 8.2): read as none sent.
        next_joint: if f.has("next_joint") { f.num("next_joint")? } else { 0 },
        next_group: if f.has("next_group") { f.num("next_group")? } else { 0 },
        invitations: if f.has("invitations") {
            f.mapped("invitations", invitations_of)?
        } else {
            Vec::new()
        },
    };
    while lines.peek_starts_with("instance") {
        let (n, rest) = lines.expect("instance")?;
        let f = Fields::new(n, rest);
        let mut population = PopulationState {
            next_client_id: f.num("next_id")?,
            free_monsters: f.keys("free_monsters")?,
            free_npcs: f.keys("free_npcs")?,
            free_ground: f.keys("free_ground")?,
            free_mates: if f.has("free_mates") {
                f.keys("free_mates")?
            } else {
                Vec::new()
            },
            ..PopulationState::default()
        };
        read_population(lines, &mut population)?;
        snapshot.instances.push(InstanceState {
            key: f.key("key")?,
            map: MapId::new(f.num("map")?),
            channel: ChannelId::new(f.num("channel")?),
            base: f.flag("base")?,
            warm_since: f.optional("warm_since")?.map(GameTime::from_millis),
            players: f.numbers("players")?,
            population,
        });
    }
    while lines.peek_starts_with("player") {
        let (n, rest) = lines.expect("player")?;
        snapshot.players.push(read_player(lines, &Fields::new(n, rest))?);
    }
    let (n, rest) = lines.expect("free")?;
    let f = Fields::new(n, rest);
    snapshot.free_players = f.keys("players")?;
    snapshot.free_instances = f.keys("instances")?;
    while lines.peek_starts_with("timer") {
        let (n, rest) = lines.expect("timer")?;
        let (kind, rest) = rest.split_once(' ').unwrap_or((rest, ""));
        let f = Fields::new(n, rest);
        snapshot.timers.push(match kind {
            "save" => TimerState::Save {
                player: f.num("player")?,
                at: f.time("at")?,
            },
            "durable_retry" => TimerState::DurableRetry {
                player: f.num("player")?,
                at: f.time("at")?,
            },
            "wind_down" => TimerState::WindDown {
                instance: f.num("instance")?,
                at: f.time("at")?,
            },
            _ => return Err(f.error(FormatErrorKind::UnexpectedLine)),
        });
    }
    while lines.peek_starts_with("pin") {
        let (n, rest) = lines.expect("pin")?;
        let f = Fields::new(n, rest);
        snapshot.pins.push(PinState {
            key: PinKey::new(f.num("key")?),
            system: f.text("system")?.into_boxed_str(),
            since: f.time("since")?,
        });
    }
    Ok(snapshot)
}

/// The `item` and `event` lines after a player's or an entry's line (`f`: its fields, which count them).
fn read_items(lines: &mut Lines<'_>, f: &Fields<'_>) -> Result<ItemsSnapshot, FormatError> {
    let mut stored = ItemsSnapshot {
        tattoos: f.mapped("tattoos", tattoos_of)?,
        ..ItemsSnapshot::default()
    };
    for _ in 0..f.num::<usize>("items")? {
        let (n, rest) = lines.expect("item")?;
        stored.items.push(read_item(&Fields::new(n, rest))?);
    }
    for _ in 0..f.num::<usize>("events")? {
        let (n, rest) = lines.expect("event")?;
        stored.events.push(read_pending(&Fields::new(n, rest))?);
    }
    Ok(stored)
}

fn read_item(f: &Fields<'_>) -> Result<(ItemPlace, ItemInstance), FormatError> {
    let bonus: Vec<i32> = f.numbers("bonus")?;
    let &[
        min_damage,
        max_damage,
        hit_rate,
        melee_defence,
        ranged_defence,
        magic_defence,
        dodge,
    ] = bonus.as_slice()
    else {
        return Err(f.error(FormatErrorKind::BadValue("bonus")));
    };
    let lines = if f.flag("lines")? {
        Some(Box::new(ItemLines {
            shell: f.mapped("shell", shell_of)?,
            runes: f.mapped("runes", runes_of_text)?,
            cellons: f.mapped("cellons", cellons_of)?,
            fairy_rate: f
                .optional("fairy")?
                .map(u16::try_from)
                .transpose()
                .map_err(|_| f.error(FormatErrorKind::BadValue("fairy")))?,
            specialist: f.mapped("sp", specialist_of)?,
            partner: f.mapped("partner", partner_of)?,
            fixed: f.has("fixed") && f.flag("fixed")?,
            charges: if f.has("charges") {
                f.optional("charges")?
                    .map(u16::try_from)
                    .transpose()
                    .map_err(|_| f.error(FormatErrorKind::BadValue("charges")))?
            } else {
                None
            },
            resistances: if f.has("res") {
                let values: Vec<i16> = f.numbers("res")?;
                <[i16; 4]>::try_from(values).map_err(|_| f.error(FormatErrorKind::BadValue("res")))?
            } else {
                [0; 4]
            },
            original: if f.has("orig") {
                f.optional("orig")?
                    .map(u32::try_from)
                    .transpose()
                    .map_err(|_| f.error(FormatErrorKind::BadValue("orig")))?
                    .map(ItemVnum::new)
            } else {
                None
            },
        }))
    } else {
        None
    };
    let lines = match lines {
        Some(mut lines) => {
            read_marks(f, &mut lines)?;
            Some(lines)
        }
        None => None,
    };
    let item = ItemInstance {
        id: ItemInstanceId::new(f.num("id")?),
        vnum: ItemVnum::new(f.num("vnum")?),
        amount: f.num("amount")?,
        rarity: f.mapped("rarity", |v| Rarity::new(v.parse().ok()?))?,
        upgrade: f.num("upgrade")?,
        bonus: RarityBonus {
            min_damage,
            max_damage,
            hit_rate,
            melee_defence,
            ranged_defence,
            magic_defence,
            dodge,
        },
        bound: f.optional("bound")?.map(CharacterId::new),
        expires_at: f.mapped("expires", |v| match v {
            "-" => Some(None),
            v => Some(Some(WallTime(v.parse().ok()?))),
        })?,
        lines,
    };
    Ok((f.mapped("place", place_of)?, item))
}

/// The marks of lines version 3 as [`write_item`] writes them (`shell_marks=<last|->,<solvent>`,
/// `rune_marks=<ruined>,<solvent>`, `sp_v3=<destroyed>,<perfections>,<gem|->,<eight values>,<wings look>`), each `-`
/// for none; absent from a recording of format 13's first writer, read as none.
fn read_marks(f: &Fields<'_>, lines: &mut ItemLines) -> Result<(), FormatError> {
    if f.has("shell_marks")
        && let Some((last, solvent)) = f.mapped_optional("shell_marks", |v| {
            let (last, solvent) = v.split_once(',')?;
            let last = match last {
                "-" => None,
                last => Some(last.parse().ok()?),
            };
            Some((last, flag_of(solvent)?))
        })?
    {
        let shell = lines
            .shell
            .as_mut()
            .ok_or_else(|| f.error(FormatErrorKind::BadValue("shell_marks")))?;
        shell.last = last;
        shell.solvent_used = solvent;
    }
    if f.has("rune_marks")
        && let Some((ruined, solvent)) = f.mapped_optional("rune_marks", |v| {
            let (ruined, solvent) = v.split_once(',')?;
            Some((flag_of(ruined)?, flag_of(solvent)?))
        })?
    {
        let runes = lines
            .runes
            .as_mut()
            .ok_or_else(|| f.error(FormatErrorKind::BadValue("rune_marks")))?;
        runes.ruined = ruined;
        runes.solvent_used = solvent;
    }
    if f.has("sp_v3")
        && let Some(marks) = f.mapped_optional("sp_v3", |v| {
            let mut n = v.split(',');
            let destroyed = flag_of(n.next()?)?;
            let count = n.next()?.parse().ok()?;
            let gem_element = match n.next()? {
                "-" => None,
                code => Some(*Element::ALL.get(code.parse::<usize>().ok()?)?),
            };
            let mut values = [0; 8];
            for value in &mut values {
                *value = n.next()?.parse().ok()?;
            }
            let wings_look = n.next()?.parse().ok()?;
            n.next()
                .is_none()
                .then_some((destroyed, Perfection { count, values }, gem_element, wings_look))
        })?
    {
        let card = lines
            .specialist
            .as_mut()
            .ok_or_else(|| f.error(FormatErrorKind::BadValue("sp_v3")))?;
        (card.destroyed, card.perfection, card.gem_element, card.wings_look) = marks;
    }
    Ok(())
}

fn flag_of(text: &str) -> Option<bool> {
    match text {
        "0" => Some(false),
        "1" => Some(true),
        _ => None,
    }
}

/// A shell as [`write_item`] writes it: `<level>[,<grade>:<option>:<value>[:<weight>]]…`, or `-` (the weight absent
/// when 0).
fn shell_of(text: &str) -> Option<Option<ShellLines>> {
    if text == "-" {
        return Some(None);
    }
    let mut words = text.split(',');
    let level = words.next()?.parse().ok()?;
    let lines = words
        .map(|word| {
            let mut parts = word.split(':');
            let line = ShellLine {
                grade: grade_of(parts.next()?)?,
                option: ShellOptionId::new(parts.next()?.parse().ok()?),
                value: parts.next()?.parse().ok()?,
                weight: match parts.next() {
                    Some(weight) => weight.parse().ok()?,
                    None => 0,
                },
            };
            parts.next().is_none().then_some(line)
        })
        .collect::<Option<Box<[_]>>>()?;
    Some(Some(ShellLines::new(level, lines)))
}

/// Runes as `<level>[,<rune>:<tier>]…`, or `-`.
fn runes_of_text(text: &str) -> Option<Option<RuneLines>> {
    if text == "-" {
        return Some(None);
    }
    let mut words = text.split(',');
    let level = words.next()?.parse().ok()?;
    let lines = words
        .map(|word| {
            let (rune, tier) = word.split_once(':')?;
            Some(RuneLine {
                rune: RuneId::new(rune.parse().ok()?),
                tier: tier.parse().ok()?,
            })
        })
        .collect::<Option<Box<[_]>>>()?;
    Some(Some(RuneLines::new(level, lines)))
}

/// Cellon lines as `<option>:<value>,…`, or `-` for none.
fn cellons_of(text: &str) -> Option<Box<[CellonLine]>> {
    if text == "-" {
        return Some(Box::default());
    }
    text.split(',')
        .map(|word| {
            let (option, value) = word.split_once(':')?;
            Some(CellonLine {
                option: CellonOptionId::new(option.parse().ok()?),
                value: value.parse().ok()?,
            })
        })
        .collect()
}

fn read_pending(f: &Fields<'_>) -> Result<PendingEvent, FormatError> {
    let key = f.mapped("key", |v| match v {
        "-" => Some(None),
        v => {
            let (version, seq) = v.split_once(':')?;
            Some(Some((version.parse().ok()?, seq.parse().ok()?)))
        }
    })?;
    let detail = match f.raw("detail")? {
        "-" => None,
        _ => Some(f.text("detail")?.into_boxed_str()),
    };
    Ok(PendingEvent {
        event: ItemEvent {
            at: f.time("at")?,
            kind: f.mapped("kind", ItemEventKind::from_name)?,
            item: match f.raw("item")? {
                "-" => None,
                _ => Some(ItemInstanceId::new(f.num("item")?)),
            },
            vnum: ItemVnum::new(f.num("vnum")?),
            amount: f.num("amount")?,
            source: f.text("source")?.into_boxed_str(),
            detail,
        },
        key,
    })
}

fn read_player(lines: &mut Lines<'_>, f: &Fields<'_>) -> Result<PlayerState, FormatError> {
    let (character, name, appearance, levels) = f.character("character")?;
    let last_walk = match f.raw("last_walk")? {
        "-" => None,
        raw => {
            let n: Vec<u64> = raw
                .split(',')
                .map(str::parse)
                .collect::<Result<_, _>>()
                .map_err(|_| f.error(FormatErrorKind::BadValue("last_walk")))?;
            let cell =
                |x: u64, y: u64| -> Option<CellPos> { Some(CellPos::new(x.try_into().ok()?, y.try_into().ok()?)) };
            let walk = match n.as_slice() {
                &[fx, fy, tx, ty, at, until] => cell(fx, fy).zip(cell(tx, ty)).map(|(from, to)| Walk {
                    from,
                    to,
                    at: GameTime::from_millis(at),
                    until: GameTime::from_millis(until),
                }),
                _ => None,
            };
            Some(walk.ok_or_else(|| f.error(FormatErrorKind::BadValue("last_walk")))?)
        }
    };
    let save: Vec<u64> = f.numbers("save")?;
    let save = match save.as_slice() {
        &[version, sent, answered, confirmed, dirty @ (0 | 1)] => SaveState {
            version,
            sent,
            answered,
            confirmed,
            dirty: dirty == 1,
            saved_at: match f.raw("saved_at")? {
                "-" => None,
                _ => {
                    let place: Vec<u16> = f.numbers("saved_at")?;
                    match place.as_slice() {
                        &[map, x, y] => Some((MapId::new(map), CellPos::new(x, y))),
                        _ => return Err(f.error(FormatErrorKind::BadValue("saved_at"))),
                    }
                }
            },
            vitals: match f.numbers::<u32>("vitals")?.as_slice() {
                &[hp, mp] => (hp, mp),
                _ => return Err(f.error(FormatErrorKind::BadValue("vitals"))),
            },
        },
        _ => return Err(f.error(FormatErrorKind::BadValue("save"))),
    };
    let items = {
        let changed = f.flag("changed")?;
        let mut items =
            Inventory::restore(read_items(lines, f)?).map_err(|_| f.error(FormatErrorKind::BadValue("items")))?;
        if changed {
            items.mark_changed();
        }
        items
    };
    let companions = read_companions(lines, f)?;
    let gold_events = read_gold_events(lines, f)?;
    Ok(PlayerState {
        key: f.key("key")?,
        session: SessionId::new(f.num("session")?),
        account: AccountId::new(f.num("account")?),
        role: f.mapped("role", role_of)?,
        channel: ChannelId::new(f.num("channel")?),
        codepage: f.mapped("codepage", codepage_of)?,
        character,
        name,
        appearance,
        levels,
        hp: f.num("hp")?,
        mp: f.num("mp")?,
        speed: f.num("speed")?,
        direction: f.num("direction")?,
        flags: PlayerFlags {
            sitting: f.flag("sitting")?,
            invisible: f.flag("invisible")?,
        },
        last_walk,
        rested_at: f.optional("rested_at")?.map(GameTime::from_millis),
        map_changed_at: f.time("map_changed_at")?,
        save,
        items,
        progress: {
            let (earned, gold, standing) = f.mapped("earned", earned_of)?;
            let mut progress = Progress::restore(
                &ProgressRecord {
                    earned,
                    gold,
                    standing,
                    gold_events,
                    points: f.mapped("points", points_of)?,
                    skills: f.mapped("skills", skills_of)?,
                    quick: f.mapped("quick", quick_of)?,
                    buffs: Vec::new(),
                    mate_limits: mate_limits(f)?,
                    auto_revive: auto_revive(f)?,
                    social: f.mapped("social", social_of)?,
                    ..ProgressRecord::default()
                },
                GameTime::ZERO,
            );
            progress.buffs = f
                .mapped("buffs", buffs_of)?
                .into_iter()
                .map(|(card, level, ends)| SavedBuff {
                    card,
                    level,
                    ends: GameTime::from_millis(ends),
                })
                .collect();
            progress
        },
        progress_changed: f.flag("progress_changed")?,
        fight: Fight {
            dead_since: f.optional("dead")?.map(GameTime::from_millis),
            revive_asked: f.flag("asked")?,
            last_damage: f.optional("hurt")?.map(GameTime::from_millis),
            last_skill: f.optional("skilled")?.map(GameTime::from_millis),
            regen_at: f.optional("regen")?.map(GameTime::from_millis),
            cast: match f.raw("cast")? {
                "-" => None,
                text => Some(cast_of(text).ok_or_else(|| f.error(FormatErrorKind::BadValue("cast")))?),
            },
            cooldowns: f.mapped("cooldowns", cooldowns_of)?,
            trace: None,
            specialist_bar: f.optional("sp_bar")?.map(GameTime::from_millis),
            specialist_ready: f.optional("sp_ready")?.map(GameTime::from_millis),
        },
        effects: f.mapped("effects", effects_of)?,
        specialist: f.mapped("transform", transformation_of)?,
        companions,
        team_delay: if f.has("team_delay") {
            f.mapped("team_delay", team_delay_of)?
        } else {
            None
        },
        cell: match f.raw("cell")? {
            "-" => None,
            _ => {
                let xy: Vec<u16> = f.numbers("cell")?;
                match xy.as_slice() {
                    &[x, y] => Some(CellPos::new(x, y)),
                    _ => return Err(f.error(FormatErrorKind::BadValue("cell"))),
                }
            }
        },
        held: f.mapped("held", held_of)?,
        forced: f.mapped("forced", forced_of)?,
        window: f.mapped("window", window_of)?,
        potion: f.optional("potion")?.map(GameTime::from_millis),
        trade: f.mapped("trade", trade_of)?,
        // Absent from a recording of format 14's first writer (task 8.3): read as none.
        social_cache: if f.has("social_cache") {
            f.mapped_optional("social_cache", social_cache_of)?
        } else {
            None
        },
    })
}

/// A player's social cache (format 14, review R1-15): `<blacklist>/<last speaker>/<ready 0|1>/<family>`, the
/// blacklist's characters comma-separated or `-`, the last speaker's game time in milliseconds or `-`, whether the
/// realm has delivered the blacklist (`0|1`), and the family
/// `<id>:<level>:<rank>:<faction>:<warehouse>:<attack and defence>:<potion>:<capacity>:<stash>:<upgrades>:<name
/// escaped>` (the upgrades `+`-separated or `-`; task 8.5) or `-`, last so `/` or `:` in a family name cannot split
/// earlier fields. Format 14's first writers read too: `<blacklist>/<last speaker>/<family>` with the blacklist
/// delivered, and the family `<id>:<level>:<rank>:<name escaped>` with no faction, rights, upgrades or bonuses.
fn social_cache_text(cache: &world::social::SocialCache) -> String {
    let blacklist = dashed(cache.blacklist.iter().map(|c| c.get().to_string()));
    let mut family = String::new();
    match &cache.family {
        Some(summary) => {
            let upgrades = if summary.upgrades.is_empty() {
                "-".to_owned()
            } else {
                summary
                    .upgrades
                    .iter()
                    .map(u32::to_string)
                    .collect::<Vec<_>>()
                    .join("+")
            };
            let _ = write!(
                family,
                "{}:{}:{}:{}:{}:{}:{}:{}:{}:{upgrades}:",
                summary.id.get(),
                summary.level,
                summary.rank,
                summary.faction,
                summary.warehouse,
                summary.attack_defence,
                summary.potion,
                summary.capacity,
                summary.stash,
            );
            escape_into(&mut family, &summary.name, true);
        }
        None => family.push('-'),
    }
    format!(
        "{blacklist}/{}/{}/{family}",
        optional(cache.last_speaker.map(GameTime::as_millis)),
        u8::from(cache.blacklist_ready)
    )
}

/// A social cache as [`social_cache_text`] writes it.
fn social_cache_of(text: &str) -> Option<world::social::SocialCache> {
    let mut parts = text.splitn(4, '/');
    let blacklist = parts.next()?;
    let last = parts.next()?;
    let third = parts.next()?;
    let (blacklist_ready, family) = match parts.next() {
        Some(family) => (
            match third {
                "0" => false,
                "1" => true,
                _ => return None,
            },
            family,
        ),
        None => (true, third),
    };
    let blacklist = match blacklist {
        "-" => Default::default(),
        list => list
            .split(',')
            .map(|word| word.parse().ok().map(CharacterId::new))
            .collect::<Option<_>>()?,
    };
    let last_speaker = match last {
        "-" => None,
        ms => Some(GameTime::from_millis(ms.parse().ok()?)),
    };
    let family = match family {
        "-" => None,
        summary => {
            let words: Vec<&str> = summary.splitn(11, ':').collect();
            match words.as_slice() {
                [id, level, rank, name] => Some(world::social::FamilySummary::new(
                    ids::FamilyId::new(id.parse().ok()?),
                    &unescape(name)?,
                    level.parse().ok()?,
                    rank.parse().ok()?,
                )),
                &[
                    id,
                    level,
                    rank,
                    faction,
                    warehouse,
                    attack,
                    potion,
                    capacity,
                    stash,
                    upgrades,
                    name,
                ] => Some(world::social::FamilySummary {
                    faction: faction.parse().ok()?,
                    warehouse: warehouse.parse().ok()?,
                    attack_defence: attack.parse().ok()?,
                    potion: potion.parse().ok()?,
                    capacity: capacity.parse().ok()?,
                    stash: stash.parse().ok()?,
                    upgrades: match upgrades {
                        "-" => Box::new([]),
                        list => list
                            .split('+')
                            .map(|v| v.parse().ok())
                            .collect::<Option<Box<[u32]>>>()?,
                    },
                    ..world::social::FamilySummary::new(
                        ids::FamilyId::new(id.parse().ok()?),
                        &unescape(name)?,
                        level.parse().ok()?,
                        rank.parse().ok()?,
                    )
                }),
                // The first writers' short form, its name holding `:`.
                _ => {
                    let mut words = summary.splitn(4, ':');
                    let (id, level, rank, name) = (words.next()?, words.next()?, words.next()?, words.next()?);
                    Some(world::social::FamilySummary::new(
                        ids::FamilyId::new(id.parse().ok()?),
                        &unescape(name)?,
                        level.parse().ok()?,
                        rank.parse().ok()?,
                    ))
                }
            }
        }
    };
    Some(world::social::SocialCache {
        blacklist,
        blacklist_ready,
        family,
        last_speaker,
    })
}

fn invite_kind_name(kind: world::social::InviteKind) -> &'static str {
    match kind {
        world::social::InviteKind::Group => "group",
        world::social::InviteKind::Friend => "friend",
        world::social::InviteKind::Family => "family",
        world::social::InviteKind::Trade => "trade",
    }
}

fn invite_kind_of(word: &str) -> Option<world::social::InviteKind> {
    match word {
        "group" => Some(world::social::InviteKind::Group),
        "friend" => Some(world::social::InviteKind::Friend),
        "family" => Some(world::social::InviteKind::Family),
        "trade" => Some(world::social::InviteKind::Trade),
        _ => None,
    }
}

fn invitations_text(invitations: &[(CharacterId, CharacterId, world::social::InviteKind, GameTime)]) -> String {
    dashed(invitations.iter().map(|&(from, to, kind, expires)| {
        format!(
            "{}:{}:{}:{}",
            from.get(),
            to.get(),
            invite_kind_name(kind),
            expires.as_millis()
        )
    }))
}

fn invitations_of(text: &str) -> Option<Vec<(CharacterId, CharacterId, world::social::InviteKind, GameTime)>> {
    if text == "-" {
        return Some(Vec::new());
    }
    text.split(',')
        .map(|entry| {
            let mut parts = entry.split(':');
            let from = CharacterId::new(parts.next()?.parse().ok()?);
            let to = CharacterId::new(parts.next()?.parse().ok()?);
            let kind = invite_kind_of(parts.next()?)?;
            let expires = GameTime::from_millis(parts.next()?.parse().ok()?);
            if parts.next().is_some() {
                return None;
            }
            Some((from, to, kind, expires))
        })
        .collect()
}

/// A character's social state (format 14): `<options>.<muted until>.<medal tier>:<until>.<family left at>`, each time
/// in microseconds since the Unix epoch, `-` for none.
fn social_text(social: Social) -> String {
    let time = |at: Option<WallTime>| at.map_or_else(|| "-".to_owned(), |at| at.0.to_string());
    format!(
        "{}.{}.{}.{}",
        social.options,
        time(social.muted_until),
        social
            .medal
            .map_or_else(|| "-".to_owned(), |medal| format!("{}:{}", medal.tier, medal.until.0)),
        time(social.family_left_at),
    )
}

fn social_of(text: &str) -> Option<Social> {
    let time = |word: &str| -> Option<Option<WallTime>> {
        match word {
            "-" => Some(None),
            word => word.parse().ok().map(|at| Some(WallTime(at))),
        }
    };
    let mut parts = text.split('.');
    let options = parts.next()?.parse().ok()?;
    let muted_until = time(parts.next()?)?;
    let medal = match parts.next()? {
        "-" => None,
        word => {
            let (tier, until) = word.split_once(':')?;
            Some(Medal {
                tier: tier.parse().ok()?,
                until: WallTime(until.parse().ok()?),
            })
        }
    };
    let family_left_at = time(parts.next()?)?;
    parts.next().is_none().then_some(Social {
        options,
        muted_until,
        medal,
        family_left_at,
    })
}

/// A player's side of a trade (format 14): `<partner>/<gold>/<registered>/<confirmed>/<items>`, the items as
/// `<pocket>:<slot>:<amount>:<item>` joined by `+` (`~` for none), the partner `-` for none. The item's number was
/// added with the trade system (task 8.7); a recording of format 14's first writer has none (read as 0: no item, so
/// such a trade closes at its confirmation).
fn trade_text(trade: &TradeSide) -> String {
    let items = if trade.items.is_empty() {
        "~".to_owned()
    } else {
        trade
            .items
            .iter()
            .map(|item| {
                format!(
                    "{}:{}:{}:{}",
                    item.pocket.code(),
                    item.slot,
                    item.amount,
                    item.item.get()
                )
            })
            .collect::<Vec<_>>()
            .join("+")
    };
    format!(
        "{}/{}/{}/{}/{items}",
        trade.partner.map_or_else(|| "-".to_owned(), |c| c.get().to_string()),
        trade.gold,
        u8::from(trade.registered),
        u8::from(trade.confirmed),
    )
}

fn trade_of(text: &str) -> Option<Option<TradeSide>> {
    if text == "-" {
        return Some(None);
    }
    let mut parts = text.split('/');
    let partner = match parts.next()? {
        "-" => None,
        word => Some(CharacterId::new(word.parse().ok()?)),
    };
    let gold = parts.next()?.parse().ok()?;
    let registered = flag_of(parts.next()?)?;
    let confirmed = flag_of(parts.next()?)?;
    let items = match parts.next()? {
        "~" => Vec::new(),
        words => words
            .split('+')
            .map(|word| {
                let mut f = word.split(':');
                let pocket = Pocket::from_code(f.next()?.parse().ok()?)?;
                let slot = f.next()?.parse().ok()?;
                let amount = f.next()?.parse().ok()?;
                let item = match f.next() {
                    Some(word) => ItemInstanceId::new(word.parse().ok()?),
                    None => ItemInstanceId::new(0),
                };
                f.next().is_none().then_some(TradeItem {
                    pocket,
                    slot,
                    item,
                    amount,
                })
            })
            .collect::<Option<Vec<_>>>()?,
    };
    parts.next().is_none().then_some(Some(TradeSide {
        partner,
        items,
        gold,
        registered,
        confirmed,
    }))
}

/// A `content` event's header (`f`) and its change set, one `file` or `removed` line per file.
fn read_content(lines: &mut Lines<'_>, f: &Fields<'_>, at: GameTime) -> Result<Event, FormatError> {
    let count: usize = f.num("files")?;
    let mut changes = ChangeSet::new();
    for _ in 0..count {
        let (n, line) = lines.next()?;
        let (kind, rest) = line.split_once(' ').unwrap_or((line, ""));
        let file = Fields::new(n, rest);
        // The kind first: a line that is not a file's is unexpected, whatever its fields.
        match kind {
            "file" => {
                let path = file.text("path")?;
                let bytes = file.mapped("bytes", hex_bytes)?;
                changes.write(path, bytes);
            }
            "removed" => {
                changes.remove(file.text("path")?);
            }
            _ => return Err(file.error(FormatErrorKind::UnexpectedLine)),
        }
    }
    if changes.len() != count {
        return Err(f.error(FormatErrorKind::BadValue("files")));
    }
    Ok(Event::Content {
        at,
        version: ContentVersion::new(f.num("version")?),
        digest: f.mapped("digest", |v| u64::from_str_radix(v, 16).ok())?,
        changes,
    })
}

fn read_event(lines: &mut Lines<'_>, n: usize, line: &str) -> Result<Event, FormatError> {
    let bad = |kind| FormatError { line: n, kind };
    if line == "flush" {
        return Ok(Event::Flush);
    }
    if line == "take" {
        return Ok(Event::Take);
    }
    if let Some(rest) = line.strip_prefix("> ") {
        let (session, text) = rest.split_once(' ').unwrap_or((rest, ""));
        return Ok(Event::Output {
            session: SessionId::new(session.parse().map_err(|_| bad(FormatErrorKind::BadValue("session")))?),
            line: unescape(text).ok_or(bad(FormatErrorKind::BadEscape))?.into_boxed_str(),
        });
    }
    if let Some(rest) = line.strip_prefix("< ") {
        return Ok(Event::Outbound(
            unescape(rest).ok_or(bad(FormatErrorKind::BadEscape))?.into_boxed_str(),
        ));
    }
    let Some(rest) = line.strip_prefix('@') else {
        return Err(bad(FormatErrorKind::UnexpectedLine));
    };
    let (at, rest) = rest.split_once(' ').ok_or(bad(FormatErrorKind::UnexpectedLine))?;
    let at = GameTime::from_millis(at.parse().map_err(|_| bad(FormatErrorKind::BadValue("@")))?);
    let (kind, rest) = rest.split_once(' ').unwrap_or((rest, ""));
    let f = Fields::new(n, rest);
    let mut packet_lines = Vec::new();
    let message = match kind {
        "timers" => return Ok(Event::Timers { at }),
        "ticks" => return Ok(Event::Ticks { at }),
        "reconciles" => return Ok(Event::Reconciles { at }),
        "content" => return read_content(lines, &f, at),
        "enter" => {
            let (id, name, appearance, levels) = f.character("character")?;
            Inbound::Enter {
                session: SessionId::new(f.num("session")?),
                account: AccountId::new(f.num("account")?),
                role: f.mapped("role", role_of)?,
                character: CharacterRecord {
                    id,
                    name,
                    class: appearance.class,
                    gender: appearance.gender,
                    hair_style: appearance.hair_style,
                    hair_color: appearance.hair_color,
                    level: levels.level,
                    job_level: levels.job,
                    hero_level: levels.hero,
                    hp: f.num("hp")?,
                    mp: f.num("mp")?,
                    map: MapId::new(f.num("map")?),
                    cell: CellPos::new(f.num("x")?, f.num("y")?),
                    items: Box::new(read_items(lines, &f)?),
                    progress: Box::new(ProgressRecord {
                        // The lines in their order: companions, then gold events.
                        companions: read_companions(lines, &f)?,
                        gold_events: read_gold_events(lines, &f)?,
                        mate_limits: mate_limits(&f)?,
                        auto_revive: auto_revive(&f)?,
                        social: f.mapped("social", social_of)?,
                        earned: f.mapped("earned", earned_of)?.0,
                        gold: f.mapped("earned", earned_of)?.1,
                        standing: f.mapped("earned", earned_of)?.2,
                        points: f.mapped("points", points_of)?,
                        skills: f.mapped("skills", skills_of)?,
                        quick: f.mapped("quick", quick_of)?,
                        buffs: f
                            .mapped("buffs", buffs_of)?
                            .into_iter()
                            .map(|(card, level, remaining_ms)| BuffRecord {
                                card,
                                level,
                                remaining_ms,
                            })
                            .collect(),
                    }),
                    save_version: f.num("save_version")?,
                },
                save_floor: f.num("save_floor")?,
                channel: ChannelId::new(f.num("channel")?),
                region: f.mapped("region", |v| Region::from_number(v.parse().ok()?))?,
            }
        }
        "packets" => {
            let count: usize = f.num("lines")?;
            for _ in 0..count {
                let (n, line) = lines.next()?;
                let text = line.strip_prefix("| ").ok_or(FormatError {
                    line: n,
                    kind: FormatErrorKind::UnexpectedLine,
                })?;
                let text = unescape(text).ok_or(FormatError {
                    line: n,
                    kind: FormatErrorKind::BadEscape,
                })?;
                packet_lines.push(text.into_boxed_str());
            }
            Inbound::Packets {
                session: SessionId::new(f.num("session")?),
            }
        }
        "exit" => Inbound::Exit {
            session: SessionId::new(f.num("session")?),
        },
        "command" => Inbound::Command {
            id: CommandId(f.num("id")?),
            name: f.text("name")?.into_boxed_str(),
            args: f.text("args")?.into_boxed_str(),
            caller: f.mapped("caller", |v| match v {
                "operator" => Some(CommandCaller::Operator),
                other => Some(CommandCaller::Session(SessionId::new(
                    other.strip_prefix("session:")?.parse().ok()?,
                ))),
            })?,
        },
        "save_done" => Inbound::SaveDone {
            character: CharacterId::new(f.num("character")?),
            session: SessionId::new(f.num("session")?),
            version: f.num("version")?,
            result: f.mapped("result", |v| match v {
                "failed" => Some(Err(SaveFailed)),
                "superseded" => Some(Ok(Saved::Superseded)),
                other => Some(Ok(Saved::Stored(other.strip_prefix("stored:")?.parse().ok()?))),
            })?,
        },
        "shutdown" => Inbound::Shutdown,
        "item_ids" => Inbound::ItemIds {
            runs: f.mapped("runs", runs_of)?.into_boxed_slice(),
        },
        "item_block" => Inbound::ItemBlock {
            generation: f.num("generation")?,
            vnums: f.mapped("vnums", vnums_of)?.into_boxed_slice(),
        },
        "item_lift" => Inbound::ItemLift {
            generation: f.num("generation")?,
        },
        "day_changed" => Inbound::DayChanged { day: f.num("day")? },
        "realm" => {
            let answer = realm::text::answer_of(rest).ok_or_else(|| f.error(FormatErrorKind::BadValue("realm")))?;
            Inbound::Realm(answer)
        }
        _ => return Err(bad(FormatErrorKind::UnexpectedLine)),
    };
    Ok(Event::Message {
        at,
        message,
        lines: packet_lines,
    })
}
