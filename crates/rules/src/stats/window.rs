//! [`window`]: what the client's character window shows, from the sheet (`docs/spec/stats/sheet.md` §5).
//!
//! The stats system (task 4.7) writes `sc` from [`Window`]'s attacks, defences and resistances (field for field, in
//! the packet's order), the maxima of `stat` from its HP and MP, the speed of `cond` from its speed, and sends a
//! packet only when its part changed ([`Window::sc_differs`], ...). The window shows the same intermediates the
//! damage pipeline reads (damage research §6.2): the attack profiles and the defence profile of the sheet.

use super::sheet::{AttackProfile, StatSheet};

/// One attack as `sc` shows it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct WindowAttack {
    /// The attack's code (`0` melee, `1` ranged, `2` magic; by class).
    pub kind: u8,
    /// The weapon's upgrade.
    pub upgrade: u8,
    /// Least damage.
    pub min: i32,
    /// Most damage.
    pub max: i32,
    /// Hit rate.
    pub hit: i32,
    /// Critical chance.
    pub crit_chance: i32,
    /// Critical damage.
    pub crit_damage: i32,
}

impl WindowAttack {
    const fn of(profile: &AttackProfile) -> Self {
        Self {
            kind: profile.code,
            upgrade: profile.upgrade,
            min: profile.min,
            max: profile.max,
            hit: profile.hit,
            crit_chance: profile.crit_chance,
            crit_damage: profile.crit_damage,
        }
    }
}

/// The character window's values.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Window {
    /// The main attack.
    pub main: WindowAttack,
    /// The secondary attack.
    pub secondary: WindowAttack,
    /// The armour's upgrade.
    pub armor_upgrade: u8,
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
    /// Fire, water, light and shadow resistance.
    pub resistances: [i32; 4],
    /// Maximum HP (`stat`).
    pub hp_max: i32,
    /// Maximum MP (`stat`).
    pub mp_max: i32,
    /// Movement speed (`cond`).
    pub speed: u8,
}

impl Window {
    /// Whether what `sc` shows differs.
    #[must_use]
    pub fn sc_differs(&self, other: &Self) -> bool {
        (
            self.main,
            self.secondary,
            self.armor_upgrade,
            self.melee_defence,
            self.melee_dodge,
            self.ranged_defence,
            self.ranged_dodge,
            self.magic_defence,
            self.resistances,
        ) != (
            other.main,
            other.secondary,
            other.armor_upgrade,
            other.melee_defence,
            other.melee_dodge,
            other.ranged_defence,
            other.ranged_dodge,
            other.magic_defence,
            other.resistances,
        )
    }

    /// Whether the HP or MP maximum (`stat`) differs.
    #[must_use]
    pub const fn maxima_differ(&self, other: &Self) -> bool {
        self.hp_max != other.hp_max || self.mp_max != other.mp_max
    }

    /// Whether the speed (`cond`) differs.
    #[must_use]
    pub const fn speed_differs(&self, other: &Self) -> bool {
        self.speed != other.speed
    }
}

/// The character window's values of a sheet.
#[must_use]
pub fn window(sheet: &StatSheet) -> Window {
    let defence = sheet.defence();
    let [fire, water, light, shadow] = defence.resistances;
    Window {
        main: WindowAttack::of(sheet.main()),
        secondary: WindowAttack::of(sheet.secondary()),
        armor_upgrade: defence.upgrade,
        melee_defence: defence.melee,
        melee_dodge: defence.melee_dodge,
        ranged_defence: defence.ranged,
        ranged_dodge: defence.ranged_dodge,
        magic_defence: defence.magic,
        resistances: [fire, water, light, shadow],
        hp_max: sheet.vitals().hp_max,
        mp_max: sheet.vitals().mp_max,
        speed: sheet.vitals().speed,
    }
}
