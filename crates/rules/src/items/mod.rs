//! Item rules shared by the systems that make or change items (`docs/spec/items/commands.md` §2,
//! `docs/spec/shops/shops.md`, `docs/spec/upgrades/rarity.md`): the rarity bonus an item rolls ([`rarity`]) and the
//! rarity a reputation-priced item rolls when bought ([`rarity::reputation_rarity`]); the draw of a shell's lines and
//! the shell upgrade's line rules ([`shells`]), the carving of runes ([`runes`]).
//!
//! Deterministic: every draw comes from the caller's generator, through [`Draw`] (the shard's, `world::Rng`) or a
//! `below` closure (`below(n)` is a number in `0..n`: the shard's generator in game, a forced value in a scenario, a
//! fixed sequence in a test). Nothing here keeps state.

pub mod rarity;
pub mod runes;
pub mod shells;

/// A source of uniform random numbers: the shard's generator implements it (`world::Rng`), tests script it.
pub trait Draw {
    /// A number in `0..bound`, every one equally likely; `0` when `bound` is `0`.
    fn below(&mut self, bound: u64) -> u64;
}

/// What an item's rarity added when it was made: a weapon's damage and hit rate, armour's defences and dodge. Rolled
/// once at creation and kept, so a later change of the rules or the content does not change an item someone owns.
///
/// Source: reference server, item instance (its weapon and armour "additional values", set by its rarity roll).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct RarityBonus {
    /// Least damage added.
    pub min_damage: i32,
    /// Most damage added.
    pub max_damage: i32,
    /// Hit rate added.
    pub hit_rate: i32,
    /// Melee defence added.
    pub melee_defence: i32,
    /// Ranged defence added.
    pub ranged_defence: i32,
    /// Magic defence added.
    pub magic_defence: i32,
    /// Dodge added.
    pub dodge: i32,
}

impl RarityBonus {
    /// Nothing added.
    pub const NONE: Self = Self {
        min_damage: 0,
        max_damage: 0,
        hit_rate: 0,
        melee_defence: 0,
        ranged_defence: 0,
        magic_defence: 0,
        dodge: 0,
    };

    /// Whether it adds nothing.
    #[must_use]
    pub fn is_none(&self) -> bool {
        *self == Self::NONE
    }
}
