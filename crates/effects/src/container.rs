//! Where an effect slot sits: the decoder's context. The same raw BCard decodes differently per container
//! (catalogue §4.2): 3.x on a skill is flat attack for that cast only, 25.1 on a worn item is a proc on hit, on a
//! consumable it fires on use.

/// A slot's cast type (`Item.dat`, `Skill.dat`, monster slots): who the effect lands on and when. The client does
/// not read it; the server does.
///
/// Source: reference server, cast type enum (0 self, 1 attack, 2 defence, 3 all targets, 4 target and self); the
/// data also holds 5 once (catalogue §0).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CastType {
    /// `0`: on the holder; on a worn item, a passive stat of the item.
    SelfCast,
    /// `1`: on the opponent of the hit.
    Attack,
    /// `2`: on the holder, when hit.
    Defence,
    /// `3`: on every target around the caster.
    AllTargets,
    /// `4`: on the target and the holder.
    TargetAndSelf,
    /// A code no source explains (the data holds 5 once).
    Other(u8),
}

impl CastType {
    /// The cast type of a stored code.
    #[must_use]
    pub const fn from_code(code: u8) -> Self {
        match code {
            0 => Self::SelfCast,
            1 => Self::Attack,
            2 => Self::Defence,
            3 => Self::AllTargets,
            4 => Self::TargetAndSelf,
            other => Self::Other(other),
        }
    }

    /// The stored code.
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::SelfCast => 0,
            Self::Attack => 1,
            Self::Defence => 2,
            Self::AllTargets => 3,
            Self::TargetAndSelf => 4,
            Self::Other(code) => code,
        }
    }
}

/// The side of the hit a worn slot's triggered effects run on.
///
/// Source: reference server, the trigger dispatch: on attack the weapons, the specialist card and the weapon skin;
/// on defence the armour, the costume suit, the wings and the hat. Other slots run no hit triggers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WornSide {
    /// Main or secondary weapon, specialist card, weapon skin.
    Attack,
    /// Armour, costume suit, wings, hat.
    Defence,
    /// Every other slot (jewellery, gloves, boots, mask, fairy, ...): passive only.
    Passive,
}

/// Which block of a buff card a slot is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CardBlock {
    /// `effects`: from the start (up to 3 slots).
    Effects,
    /// `side_effects`: after the card's side-effect delay (up to 2 slots).
    SideEffects,
}

/// The container of an effect slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Container {
    /// A worn item: passive while worn, procs by the slot's cast type and the side of the slot.
    Worn {
        /// The slot's cast type.
        cast: CastType,
        /// The side of the hit the item's slot triggers on.
        side: WornSide,
    },
    /// A consumable (potions, food, scrolls): on use.
    Consumable,
    /// A buff card: passive while it runs, periodic with an interval.
    Card {
        /// The block.
        block: CardBlock,
        /// The slot's interval as stored, 0 for none. The reference server ticks every 2 × interval seconds;
        /// the unit is an open question (`docs/spec/combat/effects.md`).
        interval: u16,
    },
    /// A skill: for its cast, on the targets its cast type names.
    Skill {
        /// The slot's cast type.
        cast: CastType,
    },
    /// A skill upgrade: modifies its base skill's casts.
    SkillUpgrade {
        /// The slot's cast type.
        cast: CastType,
    },
    /// A tattoo (a skill held as a tattoo): passive while held, procs by cast type.
    Tattoo {
        /// The slot's cast type.
        cast: CastType,
    },
    /// A monster's `basic_effects` slot (1–10): odd slots when it attacks, even slots when it is attacked.
    MonsterBasic {
        /// The slot number, from 1.
        slot: u8,
        /// The slot's cast type.
        cast: CastType,
    },
    /// A monster's `card_effects` slot: slot 1 on its first attack, the others when it dies.
    MonsterCard {
        /// The slot number, from 1.
        slot: u8,
        /// The slot's cast type.
        cast: CastType,
    },
    /// A monster's `mode_effects` slot: when its mode starts.
    MonsterMode {
        /// The slot's cast type.
        cast: CastType,
    },
    /// A carved rune line (server data: rune ids are written directly, a negative value for `x2`).
    Rune,
}
