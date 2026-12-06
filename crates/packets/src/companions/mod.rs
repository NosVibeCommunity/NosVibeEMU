//! Companions (pets and partners, `docs/spec/companions/entities.md` §4): a mate on the map (`in 2` in its two forms,
//! with `out`, `mv`, `cond`, `rest`, `say` of the entity modules), its control (`ctl`), the party list (`pinit`) and
//! the mates' gauges (`pst 2`), the mate windows (`p_clear`, `sc_p`, `sc_n`, `sc_p_stc`), and the client's orders
//! that 6.4 reads (`ptctl`, `say_p`, `n_run 4`, `npinfo`) and the attack order 6.6 reads (`suctl`, [`attack`]).
//!
//! Sources: reference server, its mate packet classes and generators (`in` for a mate and for a partner wearing its
//! card, `ctl`, `pst` of a mate, `pinit` entries, `sc_p`, `sc_n`, `sc_p_stc`, `p_clear`) and the client packets it
//! reads (`ptctl`, `say_p`, `n_run`, `npinfo`).

mod attack;

pub use attack::MateAttack;

use crate::chat::ChatText;
use crate::monsters::{NpcIn, NpcTag};
/// The `-1`-or-value field of `sc_n` (re-exported: systems build the packet without `proto`).
pub use proto::Nullable;
use proto::{DecodeError, DecodeErrorKind, Field, Reader, Writer};
use proto_derive::Packet;

/// `in 2` of a mate: an NPC's layout with its owner (kind 3, the owner's character), the entry effect never shown,
/// its sitting, its form (`-1` for its own), its name (`@`: its monster's) and `kind + 1` in field 16.
///
/// Source: reference server, a mate's `in` (the NPC packet: owner type 3, `NoEffect` 1, morph the partner card's or
/// the skin or −1, `Unknown16` the mate type + 1, the time-space fields `0` and `"0"`).
#[must_use]
#[expect(clippy::too_many_arguments, reason = "the fields of the packet that vary")]
pub fn mate_in<'a>(
    vnum: u32,
    id: u32,
    (x, y): (u16, u16),
    direction: u8,
    (hp_percent, mp_percent): (u8, u8),
    owner: u64,
    sitting: bool,
    morph: i32,
    name: &'a str,
    kind: u8,
) -> NpcIn<'a> {
    NpcIn {
        kind: NpcTag,
        vnum,
        id,
        x,
        y,
        direction,
        hp_percent,
        mp_percent,
        dialog: 0,
        faction: 0,
        owner_kind: OWNER_KIND,
        owner: i64::try_from(owner).unwrap_or(-1),
        no_entry_effect: true,
        sitting,
        morph,
        name,
        unknown_16: i32::from(kind) + 1,
        unknown_17: -1,
        unknown_18: 0,
        unknown_19: 0,
        unknown_20: 0,
        unknown_21: 0,
        unknown_22: 0,
        unknown_23: 0,
        unknown_24: 0,
        unknown_25: 0,
        unknown_26: 0,
        time_space_owner: "0",
        unknown_28: 0,
    }
}

/// The owner kind of a mate's `in`: `3`.
pub const OWNER_KIND: u8 = 3;

/// The skill of a partner card's rank S, shown in `in 2` for each slot whose skill has it (`4237`, `4238`, `4239`),
/// else `0`.
///
/// Source: reference server, a partner's `in` with its card (the three rank S markers).
pub const RANK_S_MARKERS: [u32; 3] = [4237, 4238, 4239];

/// `in 2` of a partner transformed by its card: its skills (three, `0` for an empty slot) and the rank S markers
/// instead of the NPC tail.
///
/// Source: reference server, the partner-with-card `in` packet (25 fields: `Unknown12` 1, `Unknown16` 1,
/// `Unknown17` 0, `Unknown18` 1, the three skills, the three markers, two zeros).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "in")]
pub struct PartnerCardIn<'a> {
    /// `2`.
    pub kind: NpcTag,
    /// The partner's monster.
    pub vnum: u32,
    /// Its client ID.
    pub id: u32,
    /// Its column.
    pub x: u16,
    /// Its row.
    pub y: u16,
    /// The direction it faces.
    pub direction: u8,
    /// Its HP in percent.
    pub hp_percent: u8,
    /// Its MP in percent.
    pub mp_percent: u8,
    /// Always `0`.
    pub unknown_8: i32,
    /// Its faction, `0`.
    pub faction: u8,
    /// `3`.
    pub owner_kind: u8,
    /// Its owner's character.
    pub owner: u64,
    /// Always `1`.
    pub unknown_12: i32,
    /// Whether it sits.
    pub sitting: bool,
    /// The card's item morph.
    pub morph: i32,
    /// The card's name (`^` for every space).
    pub name: &'a str,
    /// Always `1`.
    pub unknown_16: i32,
    /// Always `0`.
    pub unknown_17: i32,
    /// Always `1`.
    pub unknown_18: i32,
    /// The skills of its slots 0 to 2, `0` for none.
    pub skills: Three,
    /// The rank S marker of each slot ([`RANK_S_MARKERS`]), `0` without.
    pub rank_s: Three,
    /// Always `0`.
    pub unknown_23: i32,
    /// Always `0`.
    pub unknown_24: i32,
}

/// Three numbers in a row (a partner card's skills, its rank S markers).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Three(pub [u32; 3]);

impl<'a> Field<'a> for Three {
    fn encode(&self, w: &mut Writer<'_>) {
        for (index, value) in self.0.iter().enumerate() {
            if index > 0 {
                w.separator(b' ');
            }
            value.encode(w);
        }
    }

    fn decode(r: &mut Reader<'a>) -> Result<Self, DecodeError> {
        Ok(Self([u32::decode(r)?, u32::decode(r)?, u32::decode(r)?]))
    }
}

/// `N` fields that are always `0`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Zeros<const N: usize>;

impl<'a, const N: usize> Field<'a> for Zeros<N> {
    fn encode(&self, w: &mut Writer<'_>) {
        for index in 0..N {
            if index > 0 {
                w.separator(b' ');
            }
            w.push_str("0");
        }
    }

    fn decode(r: &mut Reader<'a>) -> Result<Self, DecodeError> {
        for _ in 0..N {
            if r.token()? != "0" {
                return Err(DecodeError::new(DecodeErrorKind::InvalidValue));
            }
        }
        Ok(Self)
    }
}

/// `ctl 2 <id> 3 0`, server to the owner: the client takes control of its mate (moves it, orders it).
///
/// Source: reference server, the mate control packet (visual type 2, `Unknown2` 3, `Unknown3` 0), sent at each map
/// join for each team member.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "ctl")]
pub struct Control {
    /// `2`.
    pub kind: NpcTag,
    /// The mate's client ID.
    pub id: u32,
    /// Always `3`.
    pub unknown_2: u8,
    /// Always `0`.
    pub unknown_3: u8,
}

impl Control {
    /// The control of mate `id`.
    #[must_use]
    pub const fn of(id: u32) -> Self {
        Self {
            kind: NpcTag,
            id,
            unknown_2: 3,
            unknown_3: 0,
        }
    }
}

/// A running buff in `pst`: `<card>.<caster level>`.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(sep = '.')]
pub struct PstBuff {
    /// The card.
    pub card: u16,
    /// The level it was cast at.
    pub level: u8,
}

/// The buffs of a `pst`: each followed by a space (the reference server's template), nothing when there is none
/// (the line then ends with the space before this field).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PstBuffs<'a>(pub &'a [PstBuff]);

impl<'a> Field<'a> for PstBuffs<'a> {
    fn encode(&self, w: &mut Writer<'_>) {
        for buff in self.0 {
            buff.encode(w);
            w.separator(b' ');
        }
    }

    fn decode(r: &mut Reader<'a>) -> Result<Self, DecodeError> {
        // Only the server writes it; a reader of recorded lines skips it.
        while r.peek().is_some() {
            r.token()?;
        }
        Ok(Self(&[]))
    }
}

/// `pst 2 <id> <kind> <hp %> <mp %> <hp> <mp> 0 0 0 <buffs>`, server to the owner: a team member's gauges in the
/// party list.
///
/// Source: reference server, the mate `pst` packet and its generator (the mate's type, HP and MP in percent and in
/// points, three zeros, each buff `card.level` followed by a space).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "pst")]
pub struct MateGauges<'a> {
    /// `2`.
    pub kind: NpcTag,
    /// The mate's client ID.
    pub id: u32,
    /// Its kind's client code (partner 0, pet 1).
    pub mate_kind: u8,
    /// HP in percent.
    pub hp_percent: u8,
    /// MP in percent.
    pub mp_percent: u8,
    /// HP.
    pub hp: u32,
    /// MP.
    pub mp: u32,
    /// Always `0`.
    pub unknown_7: u8,
    /// Always `0`.
    pub unknown_8: u8,
    /// Always `0`.
    pub unknown_9: u8,
    /// Its running buffs.
    pub buffs: PstBuffs<'a>,
}

/// One entry of `pinit`: `2|<id>|<kind>|<level>|<name>|-1|<vnum>|1|0|1|0` for a mate.
///
/// Source: reference server, the party list entry of a mate (type 2, its type, level and name, group `-1`, its monster,
/// `1`, `0`, `1`, `0`); the partner with its card has another tail (task 6.5).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(sep = '|')]
pub struct PartyMate<'a> {
    /// `2`.
    pub entity_kind: NpcTag,
    /// The mate's client ID.
    pub id: u32,
    /// Its kind's client code.
    pub mate_kind: u8,
    /// Its level.
    pub level: u8,
    /// Its name (`^` for every space).
    pub name: &'a str,
    /// No group: `-1`.
    pub group: i8,
    /// Its monster, or the partner card's morph.
    pub morph: u32,
    /// Always `1`.
    pub unknown_7: u8,
    /// Always `0`.
    pub unknown_8: u8,
    /// `1` for a mate, `-1` for a partner with its card.
    pub unknown_9: i8,
    /// `0` for a mate; absent for a partner with its card.
    pub unknown_10: Option<u8>,
}

impl<'a> PartyMate<'a> {
    /// The entry of a mate in its own form.
    #[must_use]
    pub const fn new(id: u32, mate_kind: u8, level: u8, name: &'a str, vnum: u32) -> Self {
        Self {
            entity_kind: NpcTag,
            id,
            mate_kind,
            level,
            name,
            group: -1,
            morph: vnum,
            unknown_7: 1,
            unknown_8: 0,
            unknown_9: 1,
            unknown_10: Some(0),
        }
    }
}

/// The entries of `pinit`, separated by spaces.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PartyMates<'a>(pub &'a [PartyMate<'a>]);

impl<'a> Field<'a> for PartyMates<'a> {
    fn encode(&self, w: &mut Writer<'_>) {
        for (index, entry) in self.0.iter().enumerate() {
            if index > 0 {
                w.separator(b' ');
            }
            entry.encode(w);
        }
    }

    fn decode(r: &mut Reader<'a>) -> Result<Self, DecodeError> {
        while r.peek().is_some() {
            r.token()?;
        }
        Ok(Self(&[]))
    }
}

/// `pinit <count> <entries>`, server to the player: its party list (its team members, partner first; group members
/// come with groups, Phase 8). With no entry the line is `pinit 0`.
///
/// Source: reference server, the party list packet (the ally count, the entries or nothing).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "pinit")]
pub struct PartyList<'a> {
    /// How many entries follow.
    pub count: u8,
    /// The entries.
    pub entries: Option<PartyMates<'a>>,
}

/// `p_clear`, server to the player: empties the mate windows before they are sent again.
///
/// Source: reference server, the header-only `p_clear` packet (the mate window refresh: `p_clear`, `sc_p`, `sc_n`).
#[derive(Packet, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[packet(header = "p_clear")]
pub struct ClearMates;

/// `sc_p_stc <pet pages> <partner slots>`, server to the player: how many slots its mate windows show: the pet pages
/// beyond the first (`max_pets / 10 − 1`) and the partner slots beyond three (`max_partners − 3`).
///
/// Source: reference server, the slot count packet and its generator.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "sc_p_stc")]
pub struct MateSlots {
    /// Pet pages beyond the first.
    pub pet_pages: i32,
    /// Partner slots beyond three.
    pub partner_slots: i32,
}

impl MateSlots {
    /// The counts of `pets` and `partners` slots.
    #[must_use]
    pub const fn of(pets: u8, partners: u8) -> Self {
        Self {
            pet_pages: pets as i32 / 10 - 1,
            partner_slots: partners as i32 - 3,
        }
    }
}

/// What a mate window shows of a companion's fighting numbers (`sc_p` in its fields, `sc_n` in its equipment block):
/// its stat sheet's (task 6.5), zero until it has one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MateNumbers {
    /// The weapon's upgrade (a pet: its attack upgrade).
    pub attack_upgrade: u8,
    /// Least damage.
    pub damage_min: i32,
    /// Most damage.
    pub damage_max: i32,
    /// Hit rate.
    pub hit_rate: i32,
    /// Critical chance.
    pub crit_chance: i32,
    /// Critical damage.
    pub crit_damage: i32,
    /// The armour's upgrade (a pet: its defence upgrade).
    pub defence_upgrade: u8,
    /// Melee defence.
    pub melee_defence: i32,
    /// Melee dodge.
    pub melee_dodge: i32,
    /// Ranged defence.
    pub ranged_defence: i32,
    /// Ranged dodge.
    pub ranged_dodge: i32,
    /// Magic defence.
    pub magic_defence: i32,
    /// Element (the client's code).
    pub element: u8,
    /// Fire resistance.
    pub fire: i32,
    /// Water resistance.
    pub water: i32,
    /// Light resistance.
    pub light: i32,
    /// Dark resistance.
    pub dark: i32,
}

/// `sc_p`, server to the owner: a pet in the pet window (40 fields).
///
/// Source: reference server, the pet window packet and its generator; its note on fields 33 to 39 (the client reads
/// them before can-pick-up, name and summonable once the line has 35 fields: without them it drops the pet).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "sc_p")]
pub struct PetWindow<'a> {
    /// Its slot.
    pub slot: u8,
    /// Its monster.
    pub vnum: u32,
    /// Its client ID on the owner's map; in the kennel a number of the server's (ours: no entity stands for it).
    pub id: u32,
    /// Its level.
    pub level: u8,
    /// Its loyalty.
    pub loyalty: u16,
    /// Its experience.
    pub xp: u64,
    /// Its attack kind (melee 0, ranged 1, magic 2).
    pub attack_kind: u8,
    /// Its attack upgrade.
    pub attack_upgrade: u8,
    /// Least damage.
    pub damage_min: i32,
    /// Most damage.
    pub damage_max: i32,
    /// Hit rate.
    pub hit_rate: i32,
    /// Critical chance.
    pub crit_chance: i32,
    /// Critical damage.
    pub crit_damage: i32,
    /// Its defence upgrade.
    pub defence_upgrade: u8,
    /// Melee defence.
    pub melee_defence: i32,
    /// Melee dodge.
    pub melee_dodge: i32,
    /// Ranged defence.
    pub ranged_defence: i32,
    /// Ranged dodge.
    pub ranged_dodge: i32,
    /// Magic defence.
    pub magic_defence: i32,
    /// Element.
    pub element: u8,
    /// Fire resistance.
    pub fire: i32,
    /// Water resistance.
    pub water: i32,
    /// Light resistance.
    pub light: i32,
    /// Dark resistance.
    pub dark: i32,
    /// HP.
    pub hp: u32,
    /// Most HP.
    pub hp_max: u32,
    /// MP.
    pub mp: u32,
    /// Most MP.
    pub mp_max: u32,
    /// Whether it is in the team.
    pub in_team: bool,
    /// The experience its level needs.
    pub level_xp: u64,
    /// Whether it picks items up (later: pet food).
    pub can_pick_up: bool,
    /// Its name (`^` for every space).
    pub name: &'a str,
    /// Whether the window offers to summon it into the team (ours: every kennel pet until Miniland, open question).
    pub summonable: bool,
    /// Fields 33 to 39: always `0`.
    pub unknown: Zeros<7>,
}

/// The weapon or armour a partner wears as `sc_n` writes it: `<vnum>.<rarity>.<upgrade>`, gloves and boots with
/// `0.0`, `-1` for none.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(sep = '.')]
pub struct PartnerGear {
    /// The item.
    pub vnum: u32,
    /// Its rarity.
    pub rarity: i8,
    /// Its upgrade.
    pub upgrade: u8,
}

/// The card a partner wears as `sc_n` writes it: `<vnum>.<agility>`, `-1` for none.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(sep = '.')]
pub struct PartnerCardMark {
    /// The card.
    pub vnum: u32,
    /// Its agility (0 to 100).
    pub agility: u8,
}

/// One partner skill as `sc_n` writes it: `<skill>.<rank>`, `0.0` for an empty slot.
#[derive(Packet, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[packet(sep = '.')]
pub struct PartnerSkillMark {
    /// The skill, `0` for none.
    pub skill: u32,
    /// Its rank (1 to 7), `0` for none.
    pub rank: u8,
}

/// The three skills of a partner's card in `sc_n`: `-1 -1 -1` without a card.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PartnerSkillMarks(pub Option<[PartnerSkillMark; 3]>);

impl<'a> Field<'a> for PartnerSkillMarks {
    fn encode(&self, w: &mut Writer<'_>) {
        for index in 0..3 {
            if index > 0 {
                w.separator(b' ');
            }
            match &self.0 {
                Some(skills) => skills[index].encode(w),
                None => w.push_str("-1"),
            }
        }
    }

    fn decode(r: &mut Reader<'a>) -> Result<Self, DecodeError> {
        if r.peek() == Some("-1") {
            for _ in 0..3 {
                r.token()?;
            }
            return Ok(Self(None));
        }
        let mut skills = [PartnerSkillMark::default(); 3];
        for skill in &mut skills {
            *skill = PartnerSkillMark::decode(r)?;
        }
        Ok(Self(Some(skills)))
    }
}

/// `sc_n`, server to the owner: a partner in the partner window (28 fields, two of them blocks).
///
/// Source: reference server, the partner window packet and its generator (its worn items, its attack kind, the 17
/// numbers of its equipment block, its gauges, team mark, level experience, name, form, summonable, card and its
/// skills, two zeros, the card's upgrade).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "sc_n")]
pub struct PartnerWindow<'a> {
    /// Its slot.
    pub slot: u8,
    /// Its monster.
    pub vnum: u32,
    /// Its client ID on the owner's map; in the kennel a number of the server's.
    pub id: u32,
    /// Its level.
    pub level: u8,
    /// Its loyalty.
    pub loyalty: u16,
    /// Its experience.
    pub xp: u64,
    /// Its weapon.
    pub weapon: Nullable<PartnerGear>,
    /// Its armour.
    pub armor: Nullable<PartnerGear>,
    /// Its gloves (rarity and upgrade `0`).
    pub gloves: Nullable<PartnerGear>,
    /// Its boots (rarity and upgrade `0`).
    pub boots: Nullable<PartnerGear>,
    /// Always `0`.
    pub unknown_10: i32,
    /// Always `0`.
    pub unknown_11: i32,
    /// Its attack kind.
    pub attack_kind: u8,
    /// The weapon's upgrade.
    pub attack_upgrade: u8,
    /// Least damage.
    pub damage_min: i32,
    /// Most damage.
    pub damage_max: i32,
    /// Hit rate.
    pub hit_rate: i32,
    /// Critical chance.
    pub crit_chance: i32,
    /// Critical damage.
    pub crit_damage: i32,
    /// The armour's upgrade.
    pub defence_upgrade: u8,
    /// Melee defence.
    pub melee_defence: i32,
    /// Melee dodge.
    pub melee_dodge: i32,
    /// Ranged defence.
    pub ranged_defence: i32,
    /// Ranged dodge.
    pub ranged_dodge: i32,
    /// Magic defence.
    pub magic_defence: i32,
    /// Element.
    pub element: u8,
    /// Fire resistance.
    pub fire: i32,
    /// Water resistance.
    pub water: i32,
    /// Light resistance.
    pub light: i32,
    /// Dark resistance.
    pub dark: i32,
    /// HP.
    pub hp: u32,
    /// Most HP.
    pub hp_max: u32,
    /// MP.
    pub mp: u32,
    /// Most MP.
    pub mp_max: u32,
    /// Whether it is in the team.
    pub in_team: bool,
    /// The experience its level needs.
    pub level_xp: u64,
    /// Its name.
    pub name: &'a str,
    /// Its form: the card's morph while transformed, its skin, else `-1`.
    pub morph: i32,
    /// Whether the window offers to summon it into the team.
    pub summonable: bool,
    /// Its card and the card's agility.
    pub card: Nullable<PartnerCardMark>,
    /// The card's three skills.
    pub skills: PartnerSkillMarks,
    /// Always `0`.
    pub unknown_25: i32,
    /// Always `0`.
    pub unknown_26: i32,
    /// The card's upgrade, `0` without a card.
    pub card_upgrade: u8,
}

/// One mate a `ptctl` moves: `<id> <x> <y>`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MateOrder {
    /// The mate's client ID.
    pub id: u32,
    /// The column it goes to.
    pub x: u16,
    /// The row it goes to.
    pub y: u16,
}

/// The mates of a `ptctl`: at most [`MateOrders::CAPACITY`], read to the end of the line. A fixed array: decoding
/// allocates nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MateOrders {
    orders: [Option<MateOrder>; MateOrders::CAPACITY],
}

impl MateOrders {
    /// The most mates one `ptctl` moves: a team's two, with room for a time-space's partners.
    pub const CAPACITY: usize = 4;

    /// The orders.
    pub fn iter(&self) -> impl Iterator<Item = MateOrder> + '_ {
        self.orders.iter().flatten().copied()
    }

    /// The orders of `list`, or `None` beyond [`MateOrders::CAPACITY`].
    #[must_use]
    pub fn new(list: &[MateOrder]) -> Option<Self> {
        if list.len() > Self::CAPACITY {
            return None;
        }
        let mut orders = [None; Self::CAPACITY];
        for (slot, order) in orders.iter_mut().zip(list) {
            *slot = Some(*order);
        }
        Some(Self { orders })
    }
}

impl<'a> Field<'a> for MateOrders {
    fn encode(&self, w: &mut Writer<'_>) {
        for (index, order) in self.iter().enumerate() {
            if index > 0 {
                w.separator(b' ');
            }
            order.id.encode(w);
            w.separator(b' ');
            order.x.encode(w);
            w.separator(b' ');
            order.y.encode(w);
        }
    }

    fn decode(r: &mut Reader<'a>) -> Result<Self, DecodeError> {
        let mut orders = [None; Self::CAPACITY];
        let mut count = 0;
        while !r.is_at_end() {
            let order = MateOrder {
                id: u32::decode(r)?,
                x: u16::decode(r)?,
                y: u16::decode(r)?,
            };
            let slot = orders
                .get_mut(count)
                .ok_or(DecodeError::new(DecodeErrorKind::InvalidValue))?;
            *slot = Some(order);
            count += 1;
        }
        Ok(Self { orders })
    }
}

/// `ptctl <map> <count> <id> <x> <y> ...`, client to server: the client moves its mates (each to a cell).
///
/// Source: reference server, the `ptctl` packet (the map, the count, then `<id> <x> <y>` triples it reads `count`
/// of, to the end of the line).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "ptctl")]
pub struct MoveMates {
    /// The map the client is on.
    pub map: u16,
    /// How many triples follow.
    pub count: u8,
    /// The triples.
    #[packet(rest)]
    pub orders: MateOrders,
}

/// `say_p <id> <message>`, client to server: the player makes its mate say something.
///
/// Source: reference server, the `say_p` packet (the mate's ID, the message to the end of the line).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "say_p")]
pub struct MateSay<'a> {
    /// The mate's client ID.
    pub id: u32,
    /// What it says.
    pub message: ChatText<'a>,
}

/// `n_run <kind> <action> <entity kind> <id>`, client to server: an NPC dialog's action; kind `4` acts on one of the
/// player's mates (its ID is the mate's, which `sc_p`/`sc_n` gave).
///
/// Source: reference server, the `n_run` packet (run type, argument, visual type, NPC ID) and its mate handler.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "n_run")]
pub struct DialogRun {
    /// The run kind: [`DialogRun::MATE`] for a mate's actions.
    pub run: u16,
    /// The action.
    pub action: i32,
    /// The entity kind (`3` for a mate's actions, as the reference server's prompts write it).
    pub entity_kind: Option<u8>,
    /// The entity's ID.
    pub id: Option<i64>,
}

impl DialogRun {
    /// The run kind of a mate's actions.
    pub const MATE: u16 = 4;
}

/// The mate actions of `n_run 4` (the reference server's mate run types).
///
/// Source: reference server, its mate `n_run` type enum.
pub mod mate_action {
    /// In the owner's Miniland: join it in the team or go back.
    pub const COMPANY_OR_SEND_BACK: i32 = 2;
    /// In the owner's Miniland: stay there.
    pub const STAY: i32 = 3;
    /// Anywhere but the Miniland: asks whether to send it back (`qna` with [`TRIGGER_KICK`]).
    pub const KICK_FROM_ANYWHERE: i32 = 4;
    /// The question answered: the delay bar, then [`KICK`].
    pub const TRIGGER_KICK: i32 = 5;
    /// The bar over: back to the kennel.
    pub const KICK: i32 = 6;
    /// Summon a kennel mate into the team: the delay bar, then [`SUMMON`].
    pub const TRIGGER_SUMMON: i32 = 7;
    /// The bar over: it joins the team.
    pub const SUMMON: i32 = 9;
}

/// `npinfo <page>`, client to server: the player opens its mate window (a page of ten pets).
///
/// Source: reference server, the `npinfo` packet and handler (`p_clear`, the pets of the page, `sc_n`).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "npinfo")]
pub struct MateWindowRequest {
    /// The pet page.
    pub page: Option<u8>,
}

// Partner cards and pet skills (task 6.5, `docs/spec/companions/partner-cards.md`).
//
// Sources: reference server, its mate skill packet classes (`pdelay`, `pski`, `dpski`, `psd`, `psr`, `petski`,
// `pet_cool2`, `petsr`), the mate `c_mode` and dance `guri`, and the client packets it reads (`psl`, `ps_op`, `u_ps`,
// `u_pet`).

/// `psl <type>`, client to server: `0` starts the partner's card bar (or turns a transformed partner back), `1`
/// confirms once the bar is over.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "psl")]
pub struct PartnerTransform {
    /// `0` or `1`.
    pub step: i32,
}

/// `ps_op <partner slot> <skill slot> <option>`, client to server: learn the card skill of a slot; option `0` starts
/// the bar, `1` confirms once it is over.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "ps_op")]
pub struct PartnerLearn {
    /// The partner's slot.
    pub partner: u8,
    /// The card skill slot (0 to 2).
    pub slot: u8,
    /// `0` or `1`.
    pub option: u8,
}

/// `u_ps <mate id> <target kind> <target id> <slot> <x> <y>`, client to server: a transformed partner uses the card
/// skill of `slot` on a target (or a cell, for dashes and areas).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "u_ps")]
pub struct PartnerSkillUse {
    /// The partner's client ID.
    pub mate: u32,
    /// The target's entity kind.
    pub target_kind: u8,
    /// The target's ID.
    pub target: u64,
    /// The card skill slot.
    pub slot: u8,
    /// The cell's column.
    pub x: u16,
    /// The cell's row.
    pub y: u16,
}

/// `u_pet <mate id> <target kind> <target id> 0`, client to server: a pet uses its skill on a target.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "u_pet")]
pub struct PetSkillUse {
    /// The pet's client ID.
    pub mate: u32,
    /// The target's entity kind.
    pub target_kind: u8,
    /// The target's ID.
    pub target: u64,
    /// Always `0`.
    pub unknown_3: Option<i32>,
}

/// `pdelay <ms> <guri type> <answer>`, server to the owner: a bar before a mate's action; the client sends `answer`
/// (`#psl^1`, `#ps_op^<partner>^<slot>^1`: `^` for spaces) when it is over.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "pdelay")]
pub struct MateBar<'a> {
    /// The bar's length.
    pub delay_ms: u32,
    /// The guri type: [`MateBar::TRANSFORMING`] or [`MateBar::IDENTIFYING`].
    pub kind: u8,
    /// What the client answers.
    pub answer: &'a str,
}

impl MateBar<'_> {
    /// The transform bar's guri type.
    pub const TRANSFORMING: u8 = 3;
    /// The learning bar's guri type.
    pub const IDENTIFYING: u8 = 8;
}

/// `guri 2 2 <mate id>`, server to the map: a mate dances while its owner waits through a bar.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "guri")]
pub struct MateDance {
    /// Always `2`.
    pub kind: u8,
    /// `2`: a mate.
    pub entity_kind: u8,
    /// The mate's client ID.
    pub id: u32,
}

impl MateDance {
    /// The dance of mate `id`.
    #[must_use]
    pub const fn of(id: u32) -> Self {
        Self {
            kind: 2,
            entity_kind: 2,
            id,
        }
    }
}

/// `c_mode 2 <id> <morph> 0 0`, server to the map: a partner's look, its card's morph or `-1` for its own.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "c_mode")]
pub struct MateMode {
    /// `2`.
    pub kind: NpcTag,
    /// The mate's client ID.
    pub id: u32,
    /// The morph, `-1` for its own.
    pub morph: i32,
    /// Always `0`.
    pub unknown_3: i32,
    /// Always `0`.
    pub unknown_4: i32,
}

/// The learned skills of a transformed partner's card, in slot order (`pski`): each followed by a space.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CardSkillList<'a>(pub &'a [u32]);

impl<'a> Field<'a> for CardSkillList<'a> {
    fn encode(&self, w: &mut Writer<'_>) {
        for skill in self.0 {
            skill.encode(w);
            w.separator(b' ');
        }
    }

    fn decode(r: &mut Reader<'a>) -> Result<Self, DecodeError> {
        // Only the server writes it; a reader of recorded lines skips it.
        while r.peek().is_some() {
            r.token()?;
        }
        Ok(Self(&[]))
    }
}

/// `pski <skill> ...`, server to the owner: the skills of its transformed partner's card.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "pski")]
pub struct CardSkills<'a> {
    /// The learned skills.
    pub skills: CardSkillList<'a>,
}

/// `dpski 0`, server to the owner: its partner's card skills cleared (turned back).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "dpski")]
pub struct ClearCardSkills {
    /// `0`: the slots cleared.
    pub mode: i32,
}

/// `psd <seconds>`, server to the owner: the partner card's cooldown after turning back.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "psd")]
pub struct CardCooldown {
    /// Seconds.
    pub seconds: u32,
}

/// `psr <slot>`, server to the owner: a card skill's cooldown is over.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "psr")]
pub struct CardSkillReady {
    /// The card skill slot.
    pub slot: u8,
}

/// `petski <skill> -1 -1` (`petski -2` without one), server to the owner: its pet's skill.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "petski")]
pub struct PetSkill {
    /// The skill, `-2` for none.
    pub skill: i64,
    /// `-1` with a skill.
    pub unknown_1: Option<i32>,
    /// `-1` with a skill.
    pub unknown_2: Option<i32>,
}

impl PetSkill {
    /// The packet of a pet's skill, or of none.
    #[must_use]
    pub fn of(skill: Option<u32>) -> Self {
        skill.map_or(
            Self {
                skill: -2,
                unknown_1: None,
                unknown_2: None,
            },
            |skill| Self {
                skill: i64::from(skill),
                unknown_1: Some(-1),
                unknown_2: Some(-1),
            },
        )
    }
}

/// An empty field: nothing between two separators.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Empty;

impl<'a> Field<'a> for Empty {
    fn encode(&self, _: &mut Writer<'_>) {}

    fn decode(r: &mut Reader<'a>) -> Result<Self, DecodeError> {
        if r.peek() == Some("") {
            r.token()?;
        }
        Ok(Self)
    }
}

/// `pet_cool2  <tenths> 0 0`, server to the owner: its pet's skill cooldown in tenths of a second (the first field
/// empty).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "pet_cool2")]
pub struct PetSkillCooldown {
    /// Empty.
    pub unknown_0: Empty,
    /// Tenths of a second.
    pub tenths: u32,
    /// Always `0`.
    pub unknown_2: i32,
    /// Always `0`.
    pub unknown_3: i32,
}

/// `petsr 0`, server to the owner: its pet's skill may be used again.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "petsr")]
pub struct PetSkillReady {
    /// Always `0`.
    pub unknown_0: i32,
}
