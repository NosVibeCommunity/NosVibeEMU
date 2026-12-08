//! The item information window: the forms of `e_info` (weapons, armour, costumes, fashion, amulets, fairies,
//! jewellery) and `slinfo` (specialist cards).
//!
//! Sources: reference server, its item information packets and their generator (which form for which item, and what
//! each field holds; its client notes on the shell and rune fields).

use std::borrow::Cow;

use ids::{ItemVnum, SkillVnum};
use proto::{DecodeError, DecodeErrorKind, Field, Nullable, Reader, Writer};
use proto_derive::Packet;

/// One shell line: `<rank>.<option>.<value>` (an armour option's code less 50, as the client numbers them).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(sep = '.')]
pub struct ShellEntry {
    /// The line's rank (the reference server's shell effect category, armour ones less 12).
    pub rank: u8,
    /// The option.
    pub option: u8,
    /// Its value.
    pub value: i32,
}

/// The shell part of a weapon's or armour's `e_info`: a leading value the client shows as `(n%10/n/10)` when it is
/// positive (always `0` here), then each line, all separated by spaces. Never empty on a line: the leading value is
/// always written, so the client never reads the rune level in its place.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ShellList<'a> {
    /// The leading value.
    pub value: u8,
    /// The lines.
    pub lines: Cow<'a, [ShellEntry]>,
}

impl<'a> Field<'a> for ShellList<'a> {
    fn encode(&self, w: &mut Writer<'_>) {
        self.value.encode(w);
        for line in self.lines.iter() {
            w.separator(b' ');
            line.encode(w);
        }
    }

    fn decode(r: &mut Reader<'a>) -> Result<Self, DecodeError> {
        let value = u8::decode(r)?;
        let mut lines = Vec::new();
        while r.peek().is_some_and(|token| token.contains('.')) {
            lines.push(ShellEntry::decode(r)?);
        }
        Ok(Self {
            value,
            lines: Cow::Owned(lines),
        })
    }
}

/// One carved rune line: `<type>.<sub-type>.<first × 4>.<second × 4>.<level>` (a BCard as the client stores it, and
/// the line's level).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(sep = '.')]
pub struct RuneEntry {
    /// The BCard type.
    pub kind: u8,
    /// The BCard sub-type.
    pub sub: u8,
    /// The first value as stored (× 4).
    pub first: i32,
    /// The second value as stored (× 4).
    pub second: i32,
    /// The line's level.
    pub level: u8,
}

/// The rune part of a weapon's or armour's `e_info`: each line, then one closing number the client reads from the
/// last field (shown as a percentage when positive, `0` hides it). Without lines it is the closing number alone.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RuneList<'a> {
    /// The lines.
    pub lines: Cow<'a, [RuneEntry]>,
    /// The closing number.
    pub closing: i32,
}

impl<'a> Field<'a> for RuneList<'a> {
    fn encode(&self, w: &mut Writer<'_>) {
        for line in self.lines.iter() {
            line.encode(w);
            w.separator(b' ');
        }
        self.closing.encode(w);
    }

    fn decode(r: &mut Reader<'a>) -> Result<Self, DecodeError> {
        let mut lines = Vec::new();
        while r.peek().is_some_and(|token| token.contains('.')) {
            lines.push(RuneEntry::decode(r)?);
        }
        let closing = i32::decode(r)?;
        Ok(Self {
            lines: Cow::Owned(lines),
            closing,
        })
    }
}

/// One cellon line of a jewel: `<option> <level> <value>`, three fields.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
pub struct CellonEntry {
    /// The option's code.
    pub option: u8,
    /// The cellon's level.
    pub level: u8,
    /// Its value.
    pub value: i32,
}

/// A jewel's cellon lines, separated by spaces; the last field of its `e_info`, absent when it has none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CellonList<'a>(pub Cow<'a, [CellonEntry]>);

impl<'a> Field<'a> for CellonList<'a> {
    fn encode(&self, w: &mut Writer<'_>) {
        for (index, line) in self.0.iter().enumerate() {
            if index > 0 {
                w.separator(b' ');
            }
            proto::Fields::encode_fields(line, w);
        }
    }

    fn decode(r: &mut Reader<'a>) -> Result<Self, DecodeError> {
        let mut lines = Vec::new();
        while !r.is_at_end() {
            lines.push(<CellonEntry as proto::Fields<'a>>::decode_fields(r)?);
        }
        if lines.is_empty() {
            return Err(DecodeError::new(DecodeErrorKind::UnexpectedEnd));
        }
        Ok(Self(Cow::Owned(lines)))
    }
}

/// `e_info` of a weapon (`kind` `0`; `1` for a main weapon of archers alone or a secondary weapon of adventurers or
/// swordsmen alone, `5` for a main weapon of mages alone).
#[derive(Packet, Clone, Debug, PartialEq, Eq)]
#[packet(header = "e_info")]
pub struct WeaponInfo<'a> {
    /// The form: `0`, `1` or `5`.
    pub kind: u8,
    /// The item.
    #[packet(as = u32)]
    pub item: ItemVnum,
    /// Its rarity.
    pub rarity: i8,
    /// Its upgrade.
    pub upgrade: u8,
    /// Whether it is fixed (cannot be upgraded further).
    pub fixed: bool,
    /// The level it needs.
    pub level: u8,
    /// Least damage: the definition's and the rarity's.
    pub damage_min: i32,
    /// Most damage.
    pub damage_max: i32,
    /// Hit rate.
    pub hit_rate: i32,
    /// Critical chance.
    pub crit_chance: i32,
    /// Critical damage.
    pub crit_damage: i32,
    /// Ammunition left.
    pub ammo: i32,
    /// Most ammunition.
    pub max_ammo: i32,
    /// Its price.
    pub price: u64,
    /// The item it is a skin of; `-1` when none.
    #[packet(as = u32)]
    pub original: Nullable<ItemVnum>,
    /// The rarity of the shell put on it, `0` without one.
    pub shell_rarity: i8,
    /// The character it is bound to, `0` when none.
    pub bound: u64,
    /// How many shell lines.
    pub shell_count: u8,
    /// The shell lines.
    pub shells: ShellList<'a>,
    /// The carved rune level.
    pub rune_level: u8,
    /// Whether the carved runes are ruined.
    pub runes_ruined: bool,
    /// How many rune lines.
    pub rune_count: u8,
    /// The rune lines.
    pub runes: RuneList<'a>,
}

/// `e_info 2` of armour.
#[derive(Packet, Clone, Debug, PartialEq, Eq)]
#[packet(header = "e_info")]
pub struct ArmorInfo<'a> {
    /// The form: `2`.
    pub kind: u8,
    /// The item.
    #[packet(as = u32)]
    pub item: ItemVnum,
    /// Its rarity.
    pub rarity: i8,
    /// Its upgrade.
    pub upgrade: u8,
    /// Whether it is fixed.
    pub fixed: bool,
    /// The level it needs.
    pub level: u8,
    /// Melee defence: the definition's and the rarity's.
    pub melee_defence: i32,
    /// Ranged defence.
    pub ranged_defence: i32,
    /// Magic defence.
    pub magic_defence: i32,
    /// Dodge.
    pub dodge: i32,
    /// Its price.
    pub price: u64,
    /// The item it is a skin of; `-1` when none.
    #[packet(as = u32)]
    pub original: Nullable<ItemVnum>,
    /// The rarity of the shell put on it, `0` without one.
    pub shell_rarity: i8,
    /// The character it is bound to, `0` when none.
    pub bound: u64,
    /// How many shell lines.
    pub shell_count: u8,
    /// The shell lines.
    pub shells: ShellList<'a>,
    /// The carved rune level.
    pub rune_level: u8,
    /// Whether the carved runes are ruined.
    pub runes_ruined: bool,
    /// How many rune lines.
    pub rune_count: u8,
    /// The rune lines.
    pub runes: RuneList<'a>,
}

/// `e_info 2` of a costume suit.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "e_info")]
pub struct CostumeSuitInfo {
    /// The form: `2`.
    pub kind: u8,
    /// The item.
    #[packet(as = u32)]
    pub item: ItemVnum,
    /// Its rarity.
    pub rarity: i8,
    /// Its upgrade.
    pub upgrade: u8,
    /// Whether it is fixed.
    pub fixed: bool,
    /// The level it needs.
    pub level: u8,
    /// Melee defence.
    pub melee_defence: i32,
    /// Ranged defence.
    pub ranged_defence: i32,
    /// Magic defence.
    pub magic_defence: i32,
    /// Dodge.
    pub dodge: i32,
    /// Its price.
    pub price: u64,
    /// Always `-1`; meaning unknown.
    pub unknown_11: i8,
    /// `1` when it is not bound.
    pub not_bound: bool,
    /// Hours left; `-1` for an item that does not expire.
    pub hours_left: i64,
    /// The look it is drawn with instead of its own, `0` when none.
    pub skin: u32,
}

/// `e_info 3` of a costume hat.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "e_info")]
pub struct CostumeHatInfo {
    /// The form: `3`.
    pub kind: u8,
    /// The item.
    #[packet(as = u32)]
    pub item: ItemVnum,
    /// The level it needs.
    pub level: u8,
    /// Melee defence.
    pub melee_defence: i32,
    /// Ranged defence.
    pub ranged_defence: i32,
    /// Magic defence.
    pub magic_defence: i32,
    /// Dodge.
    pub dodge: i32,
    /// Fire resistance.
    pub fire: i32,
    /// Water resistance.
    pub water: i32,
    /// Light resistance.
    pub light: i32,
    /// Shadow resistance.
    pub shadow: i32,
    /// Its price.
    pub price: u64,
    /// Always `-1`; meaning unknown.
    pub unknown_12: i8,
    /// `1` when it is not bound.
    pub not_bound: bool,
    /// Hours left; `-1` for an item that does not expire.
    pub hours_left: i64,
    /// The look it is drawn with instead of its own, `0` when none.
    pub skin: u32,
}

/// `e_info 3` of the other fashion items (hats, gloves, boots, masks, weapon skins, wings).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "e_info")]
pub struct FashionInfo {
    /// The form: `3`.
    pub kind: u8,
    /// The item.
    #[packet(as = u32)]
    pub item: ItemVnum,
    /// The level it needs.
    pub level: u8,
    /// Melee defence.
    pub melee_defence: i32,
    /// Ranged defence.
    pub ranged_defence: i32,
    /// Magic defence.
    pub magic_defence: i32,
    /// Dodge.
    pub dodge: i32,
    /// Fire resistance.
    pub fire: i32,
    /// Water resistance.
    pub water: i32,
    /// Light resistance.
    pub light: i32,
    /// Shadow resistance.
    pub shadow: i32,
    /// Its price.
    pub price: u64,
    /// Its upgrade.
    pub upgrade: u8,
    /// Always `0`; meaning unknown.
    pub unknown_13: i32,
    /// Always `-1`; meaning unknown.
    pub unknown_14: i32,
}

/// `e_info 4` of an amulet or a mini-pet: its time or uses.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "e_info")]
pub struct AmuletInfo {
    /// The form: `4`.
    pub kind: u8,
    /// The item.
    #[packet(as = u32)]
    pub item: ItemVnum,
    /// The level it needs.
    pub level: u8,
    /// Its uses left, or its time (tenths of a second for an amulet, hours for a mini-pet).
    pub duration: i64,
    /// How the client counts what is left (the definition's).
    pub left_kind: i32,
    /// Always `0`; meaning unknown.
    pub unknown_5: i32,
    /// Its price.
    pub price: u64,
}

/// `e_info 4` of a fairy.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "e_info")]
pub struct FairyInfo {
    /// The form: `4`.
    pub kind: u8,
    /// The item.
    #[packet(as = u32)]
    pub item: ItemVnum,
    /// Its element (`0` neutral, `1` fire, `2` water, `3` light, `4` shadow).
    pub element: u8,
    /// Its element rate: the definition's and the instance's.
    pub rate: i32,
    /// Always `0`; meaning unknown.
    pub unknown_4: i32,
    /// Its experience.
    pub xp: i64,
    /// Its price.
    pub price: u64,
    /// `0` nothing, `1` may be traded, `2` may not (bound).
    pub trade: u8,
    /// `1` at its highest rate, `2` bound, `0` otherwise.
    pub state: u8,
    /// Monsters to defeat for its next level.
    pub monsters_left: i32,
    /// The character it is bound to, `0` when none.
    pub bound: u64,
    /// Whether its carved runes were downgraded.
    pub runes_downgraded: bool,
    /// Whether it is fixed.
    pub fixed: bool,
    /// Always `0`; meaning unknown.
    pub unknown_13: i32,
}

/// `e_info 4` of a necklace, ring or bracelet: its cellon slots and lines.
#[derive(Packet, Clone, Debug, PartialEq, Eq)]
#[packet(header = "e_info")]
pub struct JewelryInfo<'a> {
    /// The form: `4`.
    pub kind: u8,
    /// The item.
    #[packet(as = u32)]
    pub item: ItemVnum,
    /// The level it needs.
    pub level: u8,
    /// The highest cellon level it takes.
    pub max_cellon_level: u8,
    /// How many cellons it takes.
    pub max_cellons: u8,
    /// How many cellon lines it has.
    pub cellon_count: u8,
    /// Its price.
    pub price: u64,
    /// Its cellon lines; absent when it has none.
    pub cellons: Option<CellonList<'a>>,
}

/// `e_info 9` of a shell (an item of the shell kind, not applied to a weapon or an armour): its lines as
/// `<rank>.<option>.<value>`.
///
/// Source: reference servers, the shell's information packet (`e_info 9 <vnum> <upgrade> <rarity> <price> <count>`
/// then each line; an armour option less 50, an armour rank less 12).
#[derive(Packet, Clone, Debug, PartialEq, Eq)]
#[packet(header = "e_info")]
pub struct ShellInfo<'a> {
    /// The form: `9`.
    pub kind: u8,
    /// The item.
    #[packet(as = u32)]
    pub item: ItemVnum,
    /// Its upgrade.
    pub upgrade: u8,
    /// Its rarity.
    pub rarity: i8,
    /// Its price.
    pub price: u64,
    /// How many shell lines it has.
    pub shell_count: u8,
    /// Its lines; absent when it has none.
    pub shells: Option<ShellLines<'a>>,
}

/// A shell's lines in its `e_info 9`, separated by spaces (never empty: absent instead).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ShellLines<'a>(pub Cow<'a, [ShellEntry]>);

impl<'a> Field<'a> for ShellLines<'a> {
    fn encode(&self, w: &mut Writer<'_>) {
        for (index, line) in self.0.iter().enumerate() {
            if index > 0 {
                w.separator(b' ');
            }
            line.encode(w);
        }
    }

    fn decode(r: &mut Reader<'a>) -> Result<Self, DecodeError> {
        let mut lines = Vec::new();
        while !r.is_at_end() {
            lines.push(ShellEntry::decode(r)?);
        }
        if lines.is_empty() {
            return Err(DecodeError::new(DecodeErrorKind::UnexpectedEnd));
        }
        Ok(Self(Cow::Owned(lines)))
    }
}

/// `N` numbers in a row, each its own field: the runs of `slinfo` the reference server writes one by one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Numbers<const N: usize>(pub [i32; N]);

impl<const N: usize> Default for Numbers<N> {
    fn default() -> Self {
        Self([0; N])
    }
}

impl<const N: usize> Field<'_> for Numbers<N> {
    fn encode(&self, w: &mut Writer<'_>) {
        for (index, number) in self.0.iter().enumerate() {
            if index > 0 {
                w.separator(b' ');
            }
            number.encode(w);
        }
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, DecodeError> {
        let mut numbers = [0; N];
        for number in &mut numbers {
            *number = i32::decode(r)?;
        }
        Ok(Self(numbers))
    }
}

/// The skills of a specialist card in `slinfo`: their numbers joined by `.`, or `-1` when it has none.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SkillList<'a>(pub Cow<'a, [SkillVnum]>);

impl<'a> Field<'a> for SkillList<'a> {
    fn encode(&self, w: &mut Writer<'_>) {
        if self.0.is_empty() {
            w.push_str("-1");
        }
        for (index, skill) in self.0.iter().enumerate() {
            if index > 0 {
                w.separator(b'.');
            }
            skill.get().encode(w);
        }
    }

    fn decode(r: &mut Reader<'a>) -> Result<Self, DecodeError> {
        let token = r.token()?;
        if token == "-1" {
            return Ok(Self::default());
        }
        let mut parts = Reader::nested(token, b'.');
        let mut skills = Vec::new();
        while !parts.is_at_end() {
            skills.push(SkillVnum::new(u16::decode(&mut parts)?));
        }
        Ok(Self(Cow::Owned(skills)))
    }
}

/// `slinfo`, server to client: a specialist card's information window.
///
/// Source: reference server, specialist card information packet (`0` for a card of the equipment or specialist
/// pocket, `2` otherwise; then the card, its look, level, the job and reputation levels it needs, its speed, points,
/// resistances, experience, skills, points spent, upgrade, shell bonuses, stones and wings).
#[derive(Packet, Clone, Debug, PartialEq, Eq)]
#[packet(header = "slinfo")]
pub struct SpecialistCardInfo<'a> {
    /// `0` for a card the player holds, `2` otherwise.
    pub kind: u8,
    /// The card.
    #[packet(as = u32)]
    pub item: ItemVnum,
    /// The look it gives.
    pub morph: u16,
    /// Its level.
    pub level: u8,
    /// The job level it needs.
    pub job_level: u8,
    /// The reputation level it needs.
    pub reputation_level: u8,
    /// Always `0`; meaning unknown.
    pub unknown_6: i32,
    /// The speed it gives.
    pub speed: u8,
    /// Always `0`; meanings unknown.
    pub unknown_8: Numbers<5>,
    /// The specialist points it uses.
    pub points: u8,
    /// Fire resistance.
    pub fire: i32,
    /// Water resistance.
    pub water: i32,
    /// Light resistance.
    pub light: i32,
    /// Shadow resistance.
    pub shadow: i32,
    /// Its experience.
    pub xp: i64,
    /// The experience its next level needs.
    pub xp_needed: i64,
    /// Its skills.
    pub skills: SkillList<'a>,
    /// The transport number.
    pub transport: u64,
    /// Points not spent.
    pub free_points: i32,
    /// The level the points spent on attack, defence, element, HP and MP buy (each kind's cost table).
    pub spent: Numbers<4>,
    /// Its upgrade.
    pub upgrade: u8,
    /// Always `-1`; meaning unknown.
    pub unknown_28: i8,
    /// Always `0`; meaning unknown.
    pub unknown_29: i32,
    /// Whether it is destroyed (rarity −2).
    pub destroyed: bool,
    /// What the worn weapon's shell adds to attack, defence, element, HP and MP points.
    pub shell_points: Numbers<4>,
    /// Its stone upgrade.
    pub stone_upgrade: u8,
    /// Its stone bonuses: attack, defence, element, HP, fire, water, light, shadow.
    pub stones: Numbers<8>,
    /// Its gem element.
    pub gem_element: i32,
    /// The wings worn with it.
    pub wings: u32,
    /// The wings it is drawn with.
    pub wings_look: u32,
    /// Whether the wings' look may be reset.
    pub wings_resettable: bool,
}

/// `pslinfo`, server to client: a partner card's information window (`eqinfo` of a card a partner wears, or one in a
/// pocket).
///
/// Source: reference server, the partner specialist information packet and its generator (the card, its element and
/// rate, the level it needs, its speed and resistances, its three skills as `<skill>.<rank>` with `0.0` for an empty
/// slot, then its stone upgrade and the eight stone bonuses a partner card never has).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "pslinfo")]
pub struct PartnerCardInfo {
    /// The card.
    #[packet(as = u32)]
    pub item: ItemVnum,
    /// Its element's code.
    pub element: u8,
    /// Its element's rate.
    pub element_rate: i32,
    /// The level it needs.
    pub level: u8,
    /// The speed it gives.
    pub speed: u8,
    /// Fire resistance.
    pub fire: i32,
    /// Water resistance.
    pub water: i32,
    /// Light resistance.
    pub light: i32,
    /// Shadow resistance.
    pub shadow: i32,
    /// Its learned skills by slot.
    pub skills: crate::companions::PartnerSkillMarks,
    /// Its stone upgrade (`0`).
    pub stone_upgrade: u8,
    /// Its stone bonuses (`0`): attack, defence, critical defence, HP, fire, water, light, shadow.
    pub stones: Numbers<8>,
}
