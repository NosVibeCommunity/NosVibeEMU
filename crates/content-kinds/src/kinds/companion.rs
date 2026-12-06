//! The `companions` kind: the rules and tables of partners and pets (`companions.toml`; decisions D116–D125 of
//! `docs/plan/phase-6.md`): limits and loyalty, the stats formulas' per-race tables, experience (the owner's
//! multipliers by the team's state, the companions' shares, their level table), revival and its savers, regeneration,
//! partner equipment, partner cards (bar, cooldown, learning, agility, ranks, the owner's buffs and the basic attack's
//! effect) and the pets' owner buffs. Not in the client: converted once from the reference server's code and data
//! (D69's rule: then ours). The rules that read them live in the systems (companions, stats, combat, rewards); each
//! value's meaning is in `docs/spec/content/format.md` §2.

use crate::problem::{Location, Problem, Reason};
use crate::reload::ContentKind;
use ids::{CardId, ItemVnum, MonsterVnum};
use serde::{Deserialize, Serialize};
use std::fmt;

/// The highest companion level any table may name.
pub const MAX_COMPANION_LEVEL: u8 = 110;

/// The highest partner skill rank (S).
pub const MAX_RANK: u8 = 7;

/// The longest a companion timing may be: an hour.
pub const MAX_TIMING_MS: u32 = 3_600_000;

/// The largest share or multiplier (`[experience]`): 2.
pub const MAX_FACTOR: Decimal = Decimal(2 * Decimal::ONE);

/// The largest scale of a rank's skill values: 10.
pub const MAX_RANK_SCALE: Decimal = Decimal(10 * Decimal::ONE);

/// A decimal number with four places, written as a TOML number (`1.045`); kept as ten-thousandths so the tables
/// compare exactly.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Decimal(i64);

impl Decimal {
    /// The ten-thousandths of one.
    pub const ONE: i64 = 10_000;

    /// The number of `ten_thousandths`.
    #[must_use]
    pub const fn from_ten_thousandths(ten_thousandths: i64) -> Self {
        Self(ten_thousandths)
    }

    /// Its ten-thousandths.
    #[must_use]
    pub const fn ten_thousandths(self) -> i64 {
        self.0
    }

    /// `value × self`, rounded down (the reference server truncates these products).
    #[must_use]
    pub const fn times(self, value: i64) -> i64 {
        (value as i128 * self.0 as i128).div_euclid(Self::ONE as i128) as i64
    }
}

impl fmt::Display for Decimal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let sign = if self.0 < 0 { "-" } else { "" };
        let abs = self.0.unsigned_abs();
        let whole = abs / Self::ONE.unsigned_abs();
        let part = abs % Self::ONE.unsigned_abs();
        if part == 0 {
            write!(f, "{sign}{whole}")
        } else {
            let digits = format!("{part:04}");
            write!(f, "{sign}{whole}.{}", digits.trim_end_matches('0'))
        }
    }
}

impl Serialize for Decimal {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if self.0 % Self::ONE == 0 {
            serializer.serialize_i64(self.0 / Self::ONE)
        } else {
            // Exact for four places: the shortest float that reads back as these ten-thousandths.
            #[allow(clippy::cast_precision_loss)]
            let value = self.0 as f64 / Self::ONE as f64;
            serializer.serialize_f64(value)
        }
    }
}

impl<'de> Deserialize<'de> for Decimal {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visitor;
        impl serde::de::Visitor<'_> for Visitor {
            type Value = Decimal;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a number with at most four decimal places")
            }

            fn visit_i64<E: serde::de::Error>(self, value: i64) -> Result<Decimal, E> {
                value
                    .checked_mul(Decimal::ONE)
                    .map(Decimal)
                    .ok_or_else(|| E::custom("the number is too large"))
            }

            fn visit_u64<E: serde::de::Error>(self, value: u64) -> Result<Decimal, E> {
                i64::try_from(value)
                    .map_err(|_| E::custom("the number is too large"))
                    .and_then(|value| self.visit_i64(value))
            }

            #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
            fn visit_f64<E: serde::de::Error>(self, value: f64) -> Result<Decimal, E> {
                let scaled = value * Decimal::ONE as f64;
                let rounded = scaled.round();
                if !rounded.is_finite() || rounded.abs() > 1e15 {
                    return Err(E::custom("the number is too large"));
                }
                if (scaled - rounded).abs() > 1e-6 {
                    return Err(E::custom("more than four decimal places"));
                }
                Ok(Decimal(rounded as i64))
            }
        }
        deserializer.deserialize_any(Visitor)
    }
}

/// `companions.toml` as written.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CompanionsDoc {
    /// Limits, loyalty and distances.
    pub limits: Limits,
    /// The stats formulas' tables, per monster race.
    pub stats: Vec<RaceStats>,
    /// Experience.
    pub experience: CompanionExperience,
    /// Death and revival.
    pub revival: Revival,
    /// Regeneration.
    pub regeneration: CompanionRegeneration,
    /// Partner equipment.
    pub partner_gear: PartnerGear,
    /// Partner cards.
    pub partner_cards: PartnerCards,
    /// The partner cards with an owner buff or a basic attack's effect, by morph.
    #[serde(default)]
    pub partner_card: Vec<PartnerCard>,
    /// The pets that give their owner buffs.
    #[serde(default)]
    pub pet_buffs: Vec<PetBuffs>,
}

/// `[limits]`.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    /// The highest companion level (never above the owner's).
    pub max_level: u8,
    /// The most loyalty; a new companion has it.
    pub max_loyalty: u16,
    /// Loyalty a level up adds.
    pub level_up_loyalty: u16,
    /// An order (`ptctl`) may send a companion at most this many cells away.
    pub order_distance: u8,
    /// A companion this many cells or more behind its owner after a walk is placed next to it again.
    pub follow_distance: u8,
}

/// `[[stats]]`: the per-race values of the companion stats formulas (`docs/spec/companions/stats.md`; reference
/// server, its battle-entity algorithm). A race without a row has every value 0.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RaceStats {
    /// The monster race (`race.race` of the monster).
    pub race: u8,
    /// HP: `0.5 x² + (15.5 + b) x + c` with `x` the level grown by `a` and the growth factor.
    pub hp: HpCurve,
    /// MP: its own curve.
    pub mp: MpCurve,
    /// Damage, `(a, b)` per attack kind.
    pub attack: ByAttack<[i16; 2]>,
    /// Hit rate, `(a, b)` for melee and ranged (magic: a constant).
    pub hit_rate: MeleeRanged<[i16; 2]>,
    /// Dodge `(a, b)`.
    pub dodge: [i16; 2],
    /// Defence: the base per attack kind.
    pub defence_base: ByAttack<Decimal>,
    /// Defence: the growth per attack kind.
    pub defence_growth: ByAttack<Decimal>,
}

/// The HP curve's values of a race.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct HpCurve {
    /// Added to the growth factor.
    pub a: i16,
    /// Added to the linear term.
    pub b: i16,
    /// The constant.
    pub c: i32,
    /// A fixed HP instead of the curve (the race of objects).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fixed: Option<u32>,
}

/// The MP curve's values of a race.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct MpCurve {
    /// The constant.
    pub d: Decimal,
    /// Added to the growth factor.
    pub a: i16,
    /// Added to the linear term.
    pub g: i16,
    /// Added to the grown level.
    pub z: i16,
    /// A fixed MP instead of the curve (the race of objects).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fixed: Option<u32>,
}

/// A value per attack kind.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ByAttack<T> {
    /// Melee.
    pub melee: T,
    /// Ranged.
    pub ranged: T,
    /// Magic.
    pub magic: T,
}

/// A value for melee and ranged.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct MeleeRanged<T> {
    /// Melee.
    pub melee: T,
    /// Ranged.
    pub ranged: T,
}

/// `[experience]`: the owner's multipliers, the companions' shares and their level table.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CompanionExperience {
    /// The experience a companion of level `n` needs for `n + 1` before its kind's factor, from level 1.
    pub level: Vec<u64>,
    /// A pet's table: `level × pet_factor`, rounded down.
    pub pet_factor: Decimal,
    /// A partner's table: `level × partner_factor`, rounded down.
    pub partner_factor: Decimal,
    /// The owner's experience multiplier by the team's state.
    pub owner: OwnerMultipliers,
    /// A living team member's share of the monster's experience.
    pub share: Shares,
}

/// The owner's experience multiplier by the team's state (a member absent from the team is `none`).
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct OwnerMultipliers {
    /// A living pet, no partner.
    pub pet_alive: Decimal,
    /// A dead pet, no partner.
    pub pet_dead: Decimal,
    /// A living partner, no pet.
    pub partner_alive: Decimal,
    /// A dead partner, no pet.
    pub partner_dead: Decimal,
    /// Both living.
    pub both_alive: Decimal,
    /// A living pet and a dead partner.
    pub pet_alive_partner_dead: Decimal,
    /// A dead pet and a living partner.
    pub pet_dead_partner_alive: Decimal,
    /// Both dead.
    pub both_dead: Decimal,
}

/// The state of a team member for the owner's multiplier.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Member {
    /// Not in the team.
    None,
    /// In the team, alive.
    Alive,
    /// In the team, dead.
    Dead,
}

/// A living team member's share of the monster's experience.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Shares {
    /// A partner's, without a living pet.
    pub partner: Decimal,
    /// A partner's, with a living pet.
    pub partner_with_pet: Decimal,
    /// A pet's, without a living partner.
    pub pet: Decimal,
    /// A pet's, with a living partner.
    pub pet_with_partner: Decimal,
}

/// `[revival]`: a dead companion with its owner's auto-revive on comes back by a saver item.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Revival {
    /// The instant savers of a pet, the first one held used.
    pub pet_savers: Vec<u32>,
    /// The instant savers of a partner, as `pet_savers`.
    pub partner_savers: Vec<u32>,
    /// How many of an instant saver one revival takes.
    pub saver_amount: u16,
    /// An instant revival comes this long after death.
    pub instant_delay_ms: u32,
    /// With this percent of its HP and MP.
    pub instant_percent: u8,
    /// The delayed saver (without an instant one).
    pub delayed_saver: u32,
    /// How many of it one revival takes.
    pub delayed_saver_amount: u16,
    /// A delayed revival comes this long after death.
    pub delayed_delay_ms: u32,
    /// With this percent of its HP and MP.
    pub delayed_percent: u8,
    /// A companion that goes to the kennel instead keeps this much HP.
    pub kennel_hp: u32,
}

/// `[regeneration]`.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CompanionRegeneration {
    /// A standing companion regenerates every this many milliseconds.
    pub interval_ms: u32,
    /// A resting one, every this many.
    pub sitting_interval_ms: u32,
    /// No regeneration for this long after damage taken.
    pub after_damage_ms: u32,
    /// No regeneration for this long after a skill used.
    pub after_skill_ms: u32,
    /// HP and MP per regeneration while standing (out of combat).
    pub standing: u32,
    /// HP and MP per regeneration while resting.
    pub sitting: u32,
}

/// `[partner_gear]`: what a partner may wear beyond gloves and boots.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PartnerGear {
    /// The partner weapons.
    pub weapons: Vec<u32>,
    /// The partner armours.
    pub armours: Vec<u32>,
    /// A heroic item needs a partner of this level.
    pub heroic_level: u8,
}

/// `[partner_cards]`.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PartnerCards {
    /// The bar before a partner transforms (`pdelay`).
    pub bar_ms: u32,
    /// After turning back, the card may not be used again for this long.
    pub cooldown_ms: u32,
    /// The bar before a skill is learned.
    pub learn_bar_ms: u32,
    /// A partner learns skills from this level.
    pub learn_level: u8,
    /// Agility needed to learn a skill (and its most).
    pub max_agility: u8,
    /// Agility a kill adds, by how far the monster's level is above the owner's.
    pub agility: Vec<AgilityGain>,
    /// The skill ranks: chance and the scale of the skill's effect values.
    pub ranks: Vec<Rank>,
    /// A skill's buff card from this number on is a ranked buff: the card plus the rank − 1.
    pub ranked_buffs_from: u16,
}

/// A kill's agility: `gain` while the owner's level is below the monster's + `within` (the first row that holds).
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct AgilityGain {
    /// See the type.
    pub within: u8,
    /// See the type.
    pub gain: u8,
}

/// A partner skill rank.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Rank {
    /// The rank, 1 (F) to 7 (S).
    pub rank: u8,
    /// Its weight in the roll.
    pub chance: u16,
    /// The scale of its skill's effect values.
    pub scale: Decimal,
}

/// `[[partner_card]]`: a partner card (by its morph) with an owner buff or a basic attack's effect.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PartnerCard {
    /// The card's look: its item `morph` (not `specialist.morph`, its skills' upgrade type).
    pub morph: u16,
    /// The owner's buff while the partner is transformed: this card plus the average rank − 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub buff: Option<u16>,
    /// The effect of the transformed partner's basic attack.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attack_effect: Option<u16>,
}

/// `[[pet_buffs]]`: a pet (its monster) and the buffs its owner holds while it is in the team.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PetBuffs {
    /// The pet's monster.
    pub pet: u32,
    /// The buff cards.
    pub cards: Vec<u16>,
}

/// The companion rules and tables, checked ([`crate::reload::ContentPart::CompanionRules`]). Empty when the content
/// has no `companions.toml`: [`Companions::is_present`].
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Companions {
    present: bool,
    doc: CompanionsDoc,
}

impl Companions {
    /// Whether the content has `companions.toml`.
    #[must_use]
    pub const fn is_present(&self) -> bool {
        self.present
    }

    /// `[limits]`.
    #[must_use]
    pub const fn limits(&self) -> &Limits {
        &self.doc.limits
    }

    /// The stats formulas' values of a monster race (`None`: every value 0).
    #[must_use]
    pub fn race(&self, race: u8) -> Option<&RaceStats> {
        self.doc
            .stats
            .binary_search_by_key(&race, |row| row.race)
            .ok()
            .map(|at| &self.doc.stats[at])
    }

    /// `[experience]`.
    #[must_use]
    pub const fn experience(&self) -> &CompanionExperience {
        &self.doc.experience
    }

    /// The experience a companion of `level` needs for the next one (a partner's table when `partner`); none at the
    /// highest level.
    #[must_use]
    pub fn level_xp(&self, level: u8, partner: bool) -> Option<u64> {
        let experience = &self.doc.experience;
        if level == 0 || level >= self.doc.limits.max_level {
            return None;
        }
        let base = experience.level.get(usize::from(level) - 1).copied()?;
        let factor = if partner {
            experience.partner_factor
        } else {
            experience.pet_factor
        };
        u64::try_from(factor.times(i64::try_from(base).unwrap_or(i64::MAX))).ok()
    }

    /// The owner's experience multiplier for a team of `pet` and `partner` (1 with neither).
    #[must_use]
    pub const fn owner_multiplier(&self, pet: Member, partner: Member) -> Decimal {
        let owner = &self.doc.experience.owner;
        match (pet, partner) {
            (Member::None, Member::None) => Decimal(Decimal::ONE),
            (Member::Alive, Member::None) => owner.pet_alive,
            (Member::Dead, Member::None) => owner.pet_dead,
            (Member::None, Member::Alive) => owner.partner_alive,
            (Member::None, Member::Dead) => owner.partner_dead,
            (Member::Alive, Member::Alive) => owner.both_alive,
            (Member::Alive, Member::Dead) => owner.pet_alive_partner_dead,
            (Member::Dead, Member::Alive) => owner.pet_dead_partner_alive,
            (Member::Dead, Member::Dead) => owner.both_dead,
        }
    }

    /// A living partner's (`partner`) or pet's share, with the other kind's member alive or not.
    #[must_use]
    pub const fn share(&self, partner: bool, other_alive: bool) -> Decimal {
        let share = &self.doc.experience.share;
        match (partner, other_alive) {
            (true, false) => share.partner,
            (true, true) => share.partner_with_pet,
            (false, false) => share.pet,
            (false, true) => share.pet_with_partner,
        }
    }

    /// `[revival]`.
    #[must_use]
    pub const fn revival(&self) -> &Revival {
        &self.doc.revival
    }

    /// The instant savers of a partner (`partner`) or a pet, in the order they are used.
    pub fn instant_savers(&self, partner: bool) -> impl ExactSizeIterator<Item = ItemVnum> + '_ {
        let revival = &self.doc.revival;
        let savers = if partner {
            &revival.partner_savers
        } else {
            &revival.pet_savers
        };
        savers.iter().map(|&item| ItemVnum::new(item))
    }

    /// `[regeneration]`.
    #[must_use]
    pub const fn regeneration(&self) -> &CompanionRegeneration {
        &self.doc.regeneration
    }

    /// `[partner_gear]`.
    #[must_use]
    pub const fn partner_gear(&self) -> &PartnerGear {
        &self.doc.partner_gear
    }

    /// Whether `item` is a partner weapon.
    #[must_use]
    pub fn is_partner_weapon(&self, item: ItemVnum) -> bool {
        self.doc.partner_gear.weapons.binary_search(&item.get()).is_ok()
    }

    /// Whether `item` is a partner armour.
    #[must_use]
    pub fn is_partner_armour(&self, item: ItemVnum) -> bool {
        self.doc.partner_gear.armours.binary_search(&item.get()).is_ok()
    }

    /// `[partner_cards]`.
    #[must_use]
    pub const fn partner_cards(&self) -> &PartnerCards {
        &self.doc.partner_cards
    }

    /// A rank's row (1 to 7).
    #[must_use]
    pub fn rank(&self, rank: u8) -> Option<&Rank> {
        self.doc.partner_cards.ranks.iter().find(|row| row.rank == rank)
    }

    /// The agility a kill of a monster of `monster_level` adds for an owner of `owner_level`.
    #[must_use]
    pub fn agility_gain(&self, owner_level: u8, monster_level: u8) -> u8 {
        self.doc
            .partner_cards
            .agility
            .iter()
            .find(|row| u16::from(owner_level) < u16::from(monster_level) + u16::from(row.within))
            .map_or(0, |row| row.gain)
    }

    /// A partner card's row by its morph.
    #[must_use]
    pub fn partner_card(&self, morph: u16) -> Option<&PartnerCard> {
        self.doc
            .partner_card
            .binary_search_by_key(&morph, |card| card.morph)
            .ok()
            .map(|at| &self.doc.partner_card[at])
    }

    /// The owner's buff of a transformed partner card of `morph` whose learned skills' ranks add up to `rank_sum`: the
    /// card's buff plus the average rank over its three skills (at least 1) − 1.
    #[must_use]
    pub fn partner_owner_buff(&self, morph: u16, rank_sum: u16) -> Option<CardId> {
        let buff = self.partner_card(morph)?.buff?;
        let average = (rank_sum / 3).max(1);
        Some(CardId::new(buff + average - 1))
    }

    /// The card a partner card skill's buff lands as at `rank` (1 to 7): from `ranked_buffs_from` on, a ranked buff is
    /// its card plus the rank − 1; any other card is itself.
    ///
    /// Source: reference server, a partner skill's buff (the cards from 2000 are ranked: the card + rank − 1).
    #[must_use]
    pub fn ranked_card(&self, card: CardId, rank: u8) -> CardId {
        let from = self.doc.partner_cards.ranked_buffs_from;
        if from > 0 && card.get() >= from {
            CardId::new(card.get().saturating_add(u16::from(rank.max(1)) - 1))
        } else {
            card
        }
    }

    /// The buffs a pet's owner holds while it is in the team.
    pub fn pet_buffs(&self, pet: MonsterVnum) -> impl ExactSizeIterator<Item = CardId> + '_ {
        let cards = self
            .doc
            .pet_buffs
            .binary_search_by_key(&pet.get(), |row| row.pet)
            .map_or(&[][..], |at| &self.doc.pet_buffs[at].cards[..]);
        cards.iter().map(|&card| CardId::new(card))
    }

    /// The document, as checked.
    #[must_use]
    pub const fn doc(&self) -> &CompanionsDoc {
        &self.doc
    }

    /// The bytes it holds on the heap.
    #[must_use]
    pub fn heap_bytes(&self) -> usize {
        let doc = &self.doc;
        doc.stats.capacity() * size_of::<RaceStats>()
            + doc.experience.level.capacity() * size_of::<u64>()
            + (doc.revival.pet_savers.capacity()
                + doc.revival.partner_savers.capacity()
                + doc.partner_gear.weapons.capacity()
                + doc.partner_gear.armours.capacity())
                * size_of::<u32>()
            + doc.partner_cards.agility.capacity() * size_of::<AgilityGain>()
            + doc.partner_cards.ranks.capacity() * size_of::<Rank>()
            + doc.partner_card.capacity() * size_of::<PartnerCard>()
            + doc.pet_buffs.capacity() * size_of::<PetBuffs>()
            + doc
                .pet_buffs
                .iter()
                .map(|row| row.cards.capacity() * size_of::<u16>())
                .sum::<usize>()
    }

    /// The document checked: the level cap 1 to [`MAX_COMPANION_LEVEL`], the loyalty above 0, the distances above 0;
    /// each race once; the level table `max_level − 1` values above 0; every factor, multiplier, share and rank scale
    /// 0 to [`MAX_FACTOR`] (rank scales to [`MAX_RANK_SCALE`]); every timing 1 to [`MAX_TIMING_MS`], the percents 1 to 100, the saver amounts above 0;
    /// the ranks 1 to 7 each once with a chance; the agility rows by rising `within`; each partner card's morph and
    /// each pet once, each pet with a card. Whether the items, cards and monsters exist is the whole-content check.
    pub fn check(doc: &CompanionsDoc, location: &Location, problems: &mut Vec<Problem>) -> Option<Self> {
        let before = problems.len();
        let limits = &doc.limits;
        range(
            problems,
            location,
            "limits.max_level",
            i64::from(limits.max_level),
            2,
            i64::from(MAX_COMPANION_LEVEL),
        );
        range(
            problems,
            location,
            "limits.max_loyalty",
            i64::from(limits.max_loyalty),
            1,
            i64::from(u16::MAX),
        );
        range(
            problems,
            location,
            "limits.level_up_loyalty",
            i64::from(limits.level_up_loyalty),
            0,
            i64::from(limits.max_loyalty),
        );
        for (field, value) in [
            ("limits.order_distance", limits.order_distance),
            ("limits.follow_distance", limits.follow_distance),
        ] {
            range(problems, location, field, i64::from(value), 1, i64::from(u8::MAX));
        }
        let experience = &doc.experience;
        range(
            problems,
            location,
            "experience.level",
            i64::try_from(experience.level.len()).unwrap_or(i64::MAX),
            i64::from(limits.max_level.saturating_sub(1)),
            i64::from(u8::MAX),
        );
        if experience.level.contains(&0) {
            range(problems, location, "experience.level", 0, 1, i64::MAX);
        }
        let owner = &experience.owner;
        let share = &experience.share;
        let factors = [
            ("experience.pet_factor", experience.pet_factor),
            ("experience.partner_factor", experience.partner_factor),
            ("experience.owner.pet_alive", owner.pet_alive),
            ("experience.owner.pet_dead", owner.pet_dead),
            ("experience.owner.partner_alive", owner.partner_alive),
            ("experience.owner.partner_dead", owner.partner_dead),
            ("experience.owner.both_alive", owner.both_alive),
            ("experience.owner.pet_alive_partner_dead", owner.pet_alive_partner_dead),
            ("experience.owner.pet_dead_partner_alive", owner.pet_dead_partner_alive),
            ("experience.owner.both_dead", owner.both_dead),
            ("experience.share.partner", share.partner),
            ("experience.share.partner_with_pet", share.partner_with_pet),
            ("experience.share.pet", share.pet),
            ("experience.share.pet_with_partner", share.pet_with_partner),
        ];
        for (field, value) in factors {
            range(problems, location, field, value.0, 0, MAX_FACTOR.0);
        }
        let revival = &doc.revival;
        let regeneration = &doc.regeneration;
        let cards = &doc.partner_cards;
        for (field, value) in [
            ("revival.instant_delay_ms", revival.instant_delay_ms),
            ("revival.delayed_delay_ms", revival.delayed_delay_ms),
            ("regeneration.interval_ms", regeneration.interval_ms),
            ("regeneration.sitting_interval_ms", regeneration.sitting_interval_ms),
            ("partner_cards.bar_ms", cards.bar_ms),
            ("partner_cards.cooldown_ms", cards.cooldown_ms),
            ("partner_cards.learn_bar_ms", cards.learn_bar_ms),
        ] {
            range(problems, location, field, i64::from(value), 1, i64::from(MAX_TIMING_MS));
        }
        for (field, value) in [
            ("revival.instant_percent", revival.instant_percent),
            ("revival.delayed_percent", revival.delayed_percent),
        ] {
            range(problems, location, field, i64::from(value), 1, 100);
        }
        for (field, value) in [
            ("revival.saver_amount", revival.saver_amount),
            ("revival.delayed_saver_amount", revival.delayed_saver_amount),
        ] {
            range(problems, location, field, i64::from(value), 1, i64::from(u16::MAX));
        }
        range(
            problems,
            location,
            "partner_cards.learn_level",
            i64::from(cards.learn_level),
            1,
            i64::from(limits.max_level),
        );
        range(
            problems,
            location,
            "partner_cards.max_agility",
            i64::from(cards.max_agility),
            1,
            i64::from(u8::MAX),
        );
        let mut within: Option<u8> = None;
        for row in &cards.agility {
            if let Some(below) = within
                && row.within <= below
            {
                range(
                    problems,
                    location,
                    "partner_cards.agility",
                    i64::from(row.within),
                    i64::from(below) + 1,
                    i64::from(u8::MAX),
                );
            }
            within = Some(row.within);
        }
        let mut seen = [false; MAX_RANK as usize + 1];
        for row in &cards.ranks {
            range(
                problems,
                location,
                "partner_cards.ranks",
                i64::from(row.rank),
                1,
                i64::from(MAX_RANK),
            );
            range(
                problems,
                location,
                "partner_cards.ranks",
                row.scale.0,
                0,
                MAX_RANK_SCALE.0,
            );
            if row.chance == 0 {
                problems.push(Problem::new(location.field("partner_cards.ranks"), Reason::Zero));
            }
            if let Some(seen) = seen.get_mut(usize::from(row.rank)) {
                if *seen {
                    let reason = Reason::Duplicate {
                        kind: ContentKind::Companions,
                        id: u32::from(row.rank),
                    };
                    problems.push(Problem::new(location.field("partner_cards.ranks"), reason));
                }
                *seen = true;
            }
        }
        if seen[1..].iter().any(|seen| !seen) {
            problems.push(Problem::new(location.field("partner_cards.ranks"), Reason::Missing));
        }
        let mut doc = doc.clone();
        doc.stats.sort_by_key(|row| row.race);
        doc.partner_card.sort_by_key(|card| card.morph);
        doc.pet_buffs.sort_by_key(|row| row.pet);
        doc.partner_gear.weapons.sort_unstable();
        doc.partner_gear.armours.sort_unstable();
        doc.partner_cards.ranks.sort_by_key(|row| row.rank);
        duplicates(
            problems,
            location,
            "stats.race",
            doc.stats.iter().map(|row| u32::from(row.race)),
        );
        duplicates(
            problems,
            location,
            "partner_card.morph",
            doc.partner_card.iter().map(|card| u32::from(card.morph)),
        );
        duplicates(
            problems,
            location,
            "pet_buffs.pet",
            doc.pet_buffs.iter().map(|row| row.pet),
        );
        for row in &doc.pet_buffs {
            if row.cards.is_empty() {
                problems.push(Problem::new(location.field("pet_buffs.cards"), Reason::Missing));
            }
        }
        (problems.len() == before).then_some(Self { present: true, doc })
    }
}

/// Lists a sorted list's numbers written twice.
fn duplicates(problems: &mut Vec<Problem>, location: &Location, field: &'static str, ids: impl Iterator<Item = u32>) {
    let mut last = None;
    for id in ids {
        if last == Some(id) {
            let reason = Reason::Duplicate {
                kind: ContentKind::Companions,
                id,
            };
            problems.push(Problem::new(location.field(field), reason));
        }
        last = Some(id);
    }
}

/// Lists a value outside `least..=most`.
fn range(problems: &mut Vec<Problem>, location: &Location, field: &'static str, value: i64, least: i64, most: i64) {
    if !(least..=most).contains(&value) {
        problems.push(Problem::new(
            location.field(field),
            Reason::OutOfRange { value, least, most },
        ));
    }
}
