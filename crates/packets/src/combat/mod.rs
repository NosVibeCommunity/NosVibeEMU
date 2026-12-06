//! Skills, hits, death and revival (`docs/spec/combat/skills.md`, `hits.md`, `death.md`): the skill list (`ski`), the
//! quick bar (`qslot`, `qset` both ways), a skill used (`u_s`, `u_as`) and its answers (`ct`, `su`, `sr`, `cancel`),
//! a death (`die`) and a revival (`revival` from the client, `revive` to the map), the target window (`ncif`, `st`).
//!
//! Sources: reference server, the packets of the same headers and their generators (named on each).

use std::borrow::Cow;

use crate::entity::EntityRef;
use proto::{DecodeError, DecodeErrorKind, Field, Reader, Writer};
use proto_derive::Packet;

/// The skills of a `ski` after its two base skills: the tattoos (`<skill>|<level>`), then the learned skills.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SkillEntries<'a> {
    /// The tattoos: skill and level.
    pub tattoos: Cow<'a, [(u16, u8)]>,
    /// The learned skills, in the order sent.
    pub skills: Cow<'a, [u16]>,
}

impl<'a> Field<'a> for SkillEntries<'a> {
    fn encode(&self, w: &mut Writer<'_>) {
        let mut first = true;
        let mut space = |w: &mut Writer<'_>| {
            if !first {
                w.separator(b' ');
            }
            first = false;
        };
        for &(skill, level) in self.tattoos.iter() {
            space(w);
            skill.encode(w);
            w.separator(b'|');
            level.encode(w);
        }
        for skill in self.skills.iter() {
            space(w);
            skill.encode(w);
        }
    }

    fn decode(r: &mut Reader<'a>) -> Result<Self, DecodeError> {
        let mut tattoos = Vec::new();
        let mut skills = Vec::new();
        let number = |text: &str| {
            text.parse()
                .map_err(|_| DecodeError::new(DecodeErrorKind::InvalidNumber))
        };
        while !r.is_at_end() {
            let token = r.token()?;
            match token.split_once('|') {
                Some((skill, level)) => tattoos.push((
                    number(skill)?,
                    level
                        .parse()
                        .map_err(|_| DecodeError::new(DecodeErrorKind::InvalidNumber))?,
                )),
                None => skills.push(number(token)?),
            }
        }
        Ok(Self {
            tattoos: Cow::Owned(tattoos),
            skills: Cow::Owned(skills),
        })
    }
}

/// `ski`, server to client: the skill list. The skill window draws the learned skills and the tattoos from it.
///
/// Source: reference server, the skill list packet and its generator (`ski 0 <base> <base 2>`, the partner's skills,
/// then ` <tattoo>|<level>` each, then the learned skills by cast ID with the passive skills after them); the owner's
/// Phase 4 play test (2026-12-05: the tattoos are drawn from it).
#[derive(Packet, Clone, Debug, PartialEq, Eq)]
#[packet(header = "ski")]
pub struct SkillList<'a> {
    /// Always `0`.
    pub unknown: u8,
    /// The class's basic attack.
    pub base: u16,
    /// The class's second base skill.
    pub base_2: u16,
    /// The tattoos and the learned skills, left out without any.
    #[packet(rest)]
    pub entries: Option<SkillEntries<'a>>,
}

/// One slot of a quick bar as sent: `<kind>.<group>.<value>`; an empty one `0.-1.-1`.
///
/// Source: reference server, quick list element (type, inventory type or skill tab, slot or cast ID or vnum).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[packet(sep = '.')]
pub struct QuickCell {
    /// `0`: an item; `1`: a skill.
    pub kind: u8,
    /// The pocket or the skill tab; `-1` empty.
    pub group: i16,
    /// The slot, cast ID or emote number; `-1` empty.
    pub value: i16,
}

impl QuickCell {
    /// An empty slot.
    pub const EMPTY: Self = Self {
        kind: 0,
        group: -1,
        value: -1,
    };
}

/// How many slots a `qslot` carries.
pub const QUICK_CELLS: usize = 30;

/// The 30 slots of a quick bar, space separated.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct QuickCells(pub [QuickCell; QUICK_CELLS]);

impl Default for QuickCells {
    fn default() -> Self {
        Self([QuickCell::EMPTY; QUICK_CELLS])
    }
}

impl Field<'_> for QuickCells {
    fn encode(&self, w: &mut Writer<'_>) {
        for (index, cell) in self.0.iter().enumerate() {
            if index > 0 {
                w.separator(b' ');
            }
            cell.encode(w);
        }
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, DecodeError> {
        let mut cells = [QuickCell::EMPTY; QUICK_CELLS];
        for cell in &mut cells {
            *cell = QuickCell::decode(r)?;
        }
        Ok(Self(cells))
    }
}

/// `qslot`, server to client: a whole quick bar, sent for both bars at entry.
///
/// Source: reference server, the quick list packet and its generator (30 elements per bar, both bars at entry).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "qslot")]
pub struct QuickBar {
    /// The bar (0 or 1).
    pub bar: u8,
    /// Its slots.
    pub cells: QuickCells,
}

/// One slot as `qset` sends it: `<kind>.<group>.<value>.0`.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[packet(sep = '.')]
pub struct QuickSetCell {
    /// `0`: an item; `1`: a skill.
    pub kind: u8,
    /// The pocket or skill tab; `-1` empty.
    pub group: i16,
    /// The slot, cast ID or emote number; `-1` empty.
    pub value: i16,
    /// Always `0`.
    pub unknown: u8,
}

/// `qset`, server to client: one quick bar slot changed.
///
/// Source: reference server, the quick list slot packet (`qset <bar> <slot> <type>.<group>.<value>.0`; an emptied
/// slot `0.-1.-1.0`).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "qset")]
pub struct QuickSlot {
    /// The bar.
    pub bar: u8,
    /// The slot.
    pub slot: u8,
    /// What it holds.
    pub cell: QuickSetCell,
}

/// What a client's `qset` asks.
///
/// Source: reference server, quick list request types.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum QuickSetKind {
    /// `0`: put an item in a slot.
    Item = 0,
    /// `1`: put a skill in a slot.
    Skill = 1,
    /// `2`: swap two slots (the source is the request's value).
    Swap = 2,
    /// `3`: empty a slot.
    Remove = 3,
}

/// `qset`, client to server: change a quick bar slot.
///
/// Source: reference server, the quick list request (`<type> <bar> <slot> [<group> <value>]`) and its handlers.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "qset")]
pub struct QuickSet {
    /// What it asks.
    pub kind: QuickSetKind,
    /// The bar.
    pub bar: u8,
    /// The slot.
    pub slot: u8,
    /// The pocket or skill tab (set), absent otherwise.
    pub group: Option<i16>,
    /// The slot, cast ID or emote (set), or the source slot (swap).
    pub value: Option<i16>,
}

/// `u_s`, client to server: use a skill on an entity (a dash skill gives the cell it lands on).
///
/// Source: reference server, the use skill packet (`<cast id> <type> <id> [<x> <y>]`) and its handler.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "u_s")]
pub struct UseSkill {
    /// The skill's cast ID.
    pub cast_id: u16,
    /// The target.
    pub target: EntityRef,
    /// A dash's column.
    pub x: Option<u16>,
    /// A dash's row.
    pub y: Option<u16>,
}

/// `u_as`, client to server: use a skill on a cell (a ground area).
///
/// Source: reference server, the use skill on a position packet (`<cast id> <x> <y>`).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "u_as")]
pub struct UseAreaSkill {
    /// The skill's cast ID.
    pub cast_id: u16,
    /// The column.
    pub x: u16,
    /// The row.
    pub y: u16,
}

/// A number the client reads as "none" when it is `-1`: a cast or hit animation of 0 is sent as `-1`.
const fn or_none(value: i32) -> i32 {
    if value == 0 { -1 } else { value }
}

/// `ct`, server to the map: an entity starts using a skill (the cast animation).
///
/// Source: reference server, the cast packet and its generator (caster, target, the cast animation and effect, `-1`
/// for none, the skill).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "ct")]
pub struct CastStart {
    /// Who casts.
    pub caster: EntityRef,
    /// At whom.
    pub target: EntityRef,
    /// The cast animation, `-1` for none.
    pub animation: i32,
    /// The cast effect, `-1` for none.
    pub effect: i32,
    /// The skill.
    pub skill: u16,
}

impl CastStart {
    /// A cast with the skill's stored animation and effect (0 sent as `-1`).
    #[must_use]
    pub const fn new(caster: EntityRef, target: EntityRef, skill: u16, animation: i32, effect: i32) -> Self {
        Self {
            caster,
            target,
            animation: or_none(animation),
            effect: or_none(effect),
            skill,
        }
    }
}

/// `ct_n`, server to the map: a player starts using a skill on a cell (a ground area: the cast animation).
///
/// Source: reference server, the cast on a position packet and its generator (the caster, `3 -1` in place of a
/// target, the skill's stored cast animation and effect as they are, the skill).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "ct_n")]
pub struct CastOnCell {
    /// Who casts.
    pub caster: EntityRef,
    /// Always `3`.
    pub unknown_2: u8,
    /// Always `-1`.
    pub unknown_3: i8,
    /// The cast animation.
    pub animation: i32,
    /// The cast effect.
    pub effect: i32,
    /// The skill.
    pub skill: u16,
}

impl CastOnCell {
    /// A cast on a cell with the skill's stored animation and effect.
    #[must_use]
    pub const fn new(caster: EntityRef, skill: u16, animation: i32, effect: i32) -> Self {
        Self {
            caster,
            unknown_2: 3,
            unknown_3: -1,
            animation,
            effect,
            skill,
        }
    }
}

/// `bs`, server to the map: a skill used on a cell lands there (the client draws its hit animation and effect on the
/// cell; each entity hit gets its own `su`).
///
/// Source: reference server, the skill on a position packet and its generator (the caster, the cell, the skill, its
/// cooldown in tenths, its hit animation and effect, `0 0 1`), sent once per cast: before the first target's `su`,
/// or alone when the area holds no one.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "bs")]
pub struct SkillOnCell {
    /// Who used it.
    pub caster: EntityRef,
    /// The column.
    pub x: u16,
    /// The row.
    pub y: u16,
    /// The skill.
    pub skill: i32,
    /// Its cooldown in tenths of a second.
    pub cooldown: u16,
    /// The hit animation.
    pub animation: i32,
    /// The hit effect.
    pub effect: i32,
    /// Always `0`.
    pub unknown_8: i32,
    /// Always `0`.
    pub unknown_9: i32,
    /// Always `1`.
    pub unknown_10: u8,
}

/// `guri 3`, server to the map: an entity is pushed or pulled to a cell (the client slides it there).
///
/// Source: reference server, the push packet and its generator (`guri 3 <type> <id> <x> <y> 3 <speed> 2 -1 0`; the
/// speed is the moving effect's second value).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "guri")]
pub struct Pushed {
    /// Always `3`.
    pub kind: u8,
    /// Who moves.
    pub entity: EntityRef,
    /// The column it ends on.
    pub x: u16,
    /// The row.
    pub y: u16,
    /// Always `3`.
    pub unknown_5: u8,
    /// How fast it slides.
    pub speed: i32,
    /// Always `2`.
    pub unknown_7: u8,
    /// Always `-1`.
    pub unknown_8: i8,
    /// Always `0`.
    pub unknown_9: u8,
}

impl Pushed {
    /// `entity` slid to `(x, y)` at `speed`.
    #[must_use]
    pub const fn new(entity: EntityRef, x: u16, y: u16, speed: i32) -> Self {
        Self {
            kind: 3,
            entity,
            x,
            y,
            unknown_5: 3,
            speed,
            unknown_7: 2,
            unknown_8: -1,
            unknown_9: 0,
        }
    }
}

/// `su`, server to the map: a skill hit an entity.
///
/// Source: reference server, the skill hit packet and its generator (caster, target, the skill (`-1` for a reflection),
/// its cooldown in tenths, the hit animation and effect, two zeros, whether the target lives, its HP percentage, the
/// damage, the hit mode, whether it is a reflection, then the target's HP and maximum HP).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "su")]
pub struct SkillHit {
    /// Who hit.
    pub caster: EntityRef,
    /// Whom.
    pub target: EntityRef,
    /// The skill, `-1` for none.
    pub skill: i32,
    /// Its cooldown in tenths of a second.
    pub cooldown: u16,
    /// The hit animation.
    pub animation: i32,
    /// The hit effect.
    pub effect: i32,
    /// Always `0`.
    pub unknown_8: i32,
    /// Always `0`.
    pub unknown_9: i32,
    /// Whether the target lives after the hit.
    pub alive: bool,
    /// Its HP in percent after the hit.
    pub hp_percent: u8,
    /// The damage shown.
    pub damage: u32,
    /// The hit mode: 0 a hit, 1 a miss, 3 a crit; in an area 5, 4, 6; -1 a success without damage (a skill on its
    /// caster or an ally).
    pub mode: i8,
    /// Whether it is a reflection.
    pub reflection: bool,
    /// The target's HP after the hit.
    pub hp: Option<u32>,
    /// Its maximum HP.
    pub hp_max: Option<u32>,
}

/// `sr`, server to client: a skill's cooldown is over (the client draws it usable again).
///
/// Source: reference server, the skill reset packet (`sr <cast id>`), sent when a cooldown ends.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "sr")]
pub struct SkillReady {
    /// The skill's cast ID.
    pub cast_id: u16,
}

/// `cancel`, server to client: a skill use was refused (the client stops waiting for it).
///
/// Source: reference server, the cancel packet (`cancel <type> <id> 1`; a refused skill: type 0, ID 0).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "cancel")]
pub struct Cancel {
    /// `0`: not in combat; `2`: in combat.
    pub kind: u8,
    /// The ID it is about (0 for a refused skill).
    pub id: u64,
    /// Always `1`.
    pub unknown: u8,
}

impl Cancel {
    /// The answer to a refused skill use.
    pub const SKILL: Self = Self {
        kind: 0,
        id: 0,
        unknown: 1,
    };
}

/// `die`, server to the map: an entity died.
///
/// Source: reference server, the death packet (`die <type> <id> <killer type> <killer id>`).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "die")]
pub struct Died {
    /// Who died.
    pub entity: EntityRef,
    /// Who killed it (itself when nobody did).
    pub killer: EntityRef,
}

/// `revive`, server to the map: a player came back to life.
///
/// Source: reference server, the revive packet and its generator (`revive 1 <id> <lives>`: lives only in a
/// time-space, 0 elsewhere).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "revive")]
pub struct Revive {
    /// The player.
    pub entity: EntityRef,
    /// The lives left in a time-space; `0` elsewhere.
    pub lives: u8,
}

/// `revival`, client to server: the dead player's answer to the revival dialog.
///
/// Source: reference server, the revival packet (`revival <type>`: 0 pay to revive in place, 1 the save point) and
/// the dialog that sends it.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "revival")]
pub struct Revival {
    /// `0`: revive in place (paying above the free level); `1`: at the save point.
    pub kind: u8,
}

/// `ncif`, client to server: the player selected an entity (the target window asks for its state).
///
/// Source: reference server, the target information packet (`ncif <type> <id>`) and its handler (answered with `st`
/// for a living entity other than the player itself).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "ncif")]
pub struct TargetInfo {
    /// The entity.
    pub target: EntityRef,
}

/// A running effect in a `st`: `<card>.<caster level>`.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[packet(sep = '.')]
pub struct StatusBuff {
    /// The card.
    pub card: u16,
    /// Its caster's level.
    pub level: u8,
}

/// The running effects of a `st`, space separated.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StatusBuffs<'a>(pub Cow<'a, [StatusBuff]>);

impl<'a> Field<'a> for StatusBuffs<'a> {
    fn encode(&self, w: &mut Writer<'_>) {
        for (index, buff) in self.0.iter().enumerate() {
            if index > 0 {
                w.separator(b' ');
            }
            buff.encode(w);
        }
    }

    fn decode(r: &mut Reader<'a>) -> Result<Self, DecodeError> {
        let mut buffs = Vec::new();
        while !r.is_at_end() {
            buffs.push(StatusBuff::decode(r)?);
        }
        Ok(Self(Cow::Owned(buffs)))
    }
}

/// `st`, server to client: an entity's state for the target window.
///
/// Source: reference server, the status packet and its generator (type, ID, level, hero level, HP and MP in percent,
/// HP, MP, their maxima, a field the client needs to read the effects after it (its icon shows for 3 or 4 only; the
/// generator leaves it empty, which the client skips: `0` here), then each running effect as `<card>.<caster
/// level>`).
#[derive(Packet, Clone, Debug, PartialEq, Eq)]
#[packet(header = "st")]
pub struct Status<'a> {
    /// The entity.
    pub entity: EntityRef,
    /// Its level.
    pub level: u8,
    /// Its hero level (0 for a monster).
    pub hero_level: u8,
    /// Its HP in percent.
    pub hp_percent: u8,
    /// Its MP in percent.
    pub mp_percent: u8,
    /// Its HP.
    pub hp: u32,
    /// Its MP.
    pub mp: u32,
    /// Its maximum HP.
    pub hp_max: u32,
    /// Its maximum MP.
    pub mp_max: u32,
    /// `0` (see the source).
    pub unknown_10: u8,
    /// Its running effects, left out without any.
    #[packet(rest)]
    pub buffs: Option<StatusBuffs<'a>>,
}
