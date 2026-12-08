//! The player's own character: who it is (`c_info`), its form (`c_mode`), its levels (`lev`), its points (`stat`),
//! its fighting statistics (`sc`), and what a game master changes of it: its gender (`p_sex`), its size (`char_sc`)
//! and its camera zoom (`guri 15`).
//!
//! Sources: reference server, the `c_info`, `c_mode`, `lev`, `stat`, `sc`, `p_sex`, `char_sc` and `guri 15` packets
//! and their generators.

use ids::{CharacterId, Class, Gender, HairColor, HairStyle};
use proto::Nullable;
use proto_derive::Packet;

use crate::entity::EntityRef;

/// `c_info`, server to client: the player's own character, first of the map-join packets.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "c_info")]
pub struct CharacterInfo<'a> {
    /// The character's name.
    pub name: &'a str,
    /// Always `-`; meaning unknown (the client does not read it).
    pub unknown_1: &'a str,
    /// The character's group, `-1` without one.
    pub group: Nullable<u64>,
    /// The character's family, `-1` without one.
    pub family: Nullable<FamilyRef>,
    /// `<family name>(<rank name>)` in the client's language, `-` without a family; `^` for every space.
    pub family_name: &'a str,
    /// The character.
    #[packet(as = u64)]
    pub character: CharacterId,
    /// `3` for a game master, `0` otherwise.
    pub authority: u8,
    /// The character's gender.
    #[packet(as = u8)]
    pub gender: Gender,
    /// The character's hair style.
    #[packet(as = u8)]
    pub hair_style: HairStyle,
    /// The character's hair colour.
    #[packet(as = u8)]
    pub hair_color: HairColor,
    /// The character's class.
    #[packet(as = u8)]
    pub class: Class,
    /// The reputation icon, or minus the dignity icon when the character's dignity is low.
    pub reputation_icon: i16,
    /// The compliments the character received.
    pub compliment: i16,
    /// The form the character is drawn as (a specialist's or a vehicle's), `0` for its own.
    pub morph: u32,
    /// Whether the character is invisible.
    pub invisible: bool,
    /// The family's level, `0` without a family.
    pub family_level: u8,
    /// The upgrade of the specialist the character wears, `0` without one.
    pub specialist_upgrade: u8,
    /// The upgrade of the form, `0` without a specialist.
    pub morph_upgrade: u8,
    /// The arena winner mark, `0` without one.
    pub arena_winner: u8,
}

/// A family in `c_info` and `in`: `<family>.-1`.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(sep = '.')]
pub struct FamilyRef {
    /// The family's number.
    pub family: u64,
    /// Always `-1`; meaning unknown.
    pub unknown_1: i32,
}

/// `c_mode`, server to client: the form a player is drawn as. The map-join sends the player's own.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "c_mode")]
pub struct CharacterMode {
    /// The player.
    pub entity: EntityRef,
    /// The form (a specialist's, a vehicle's, a transformation's), `0` for its own.
    pub morph: u32,
    /// The upgrade of the form.
    pub morph_upgrade: u8,
    /// The second upgrade of the form.
    pub morph_upgrade_2: u8,
    /// The arena winner mark, `0` without one.
    pub arena_winner: u8,
    /// The character's size: `100` unless something changed it (reference server: player entity's default size).
    pub size: u8,
    /// The form of the wings costume worn, `0` without one.
    pub wings_morph: u32,
}

/// `lev`, server to client: the player's levels and experience.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "lev")]
pub struct Levels {
    /// The level.
    pub level: u8,
    /// The experience within the level; in thousands above level 92.
    pub level_xp: u64,
    /// The job level (the specialist's level while one is worn).
    pub job_level: u8,
    /// The experience within the job level.
    pub job_level_xp: u64,
    /// The experience the level needs; in thousands above level 92.
    pub level_xp_max: u64,
    /// The experience the job level needs.
    pub job_level_xp_max: u32,
    /// The reputation.
    pub reputation: i64,
    /// The skill points left.
    pub cp: i32,
    /// The experience within the hero level.
    pub hero_level_xp: u64,
    /// The hero level.
    pub hero_level: u8,
    /// The experience the hero level needs.
    pub hero_level_xp_max: u32,
    /// Always `0`; meaning unknown (the client reads it when present).
    pub unknown_11: i32,
}

/// `stat`, server to client: the player's HP and MP, and its options.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "stat")]
pub struct Vitals {
    /// The current HP.
    pub hp: u32,
    /// The most HP.
    pub hp_max: u32,
    /// The current MP.
    pub mp: u32,
    /// The most MP.
    pub mp_max: u32,
    /// Whether the character has just transformed (the client does not read it).
    pub transformed: bool,
    /// The character's options as bits (whispers blocked, hat hidden, ...; reference server: character option enum
    /// and the `stat` generator).
    pub options: u32,
}

impl Vitals {
    /// The option bit of a pet's automatic revival turned off.
    ///
    /// Source: reference server, the `stat` generator (`!IsPetAutoRelive ? 64`).
    pub const PET_AUTO_REVIVE_OFF: u32 = 64;

    /// The option bit of a partner's automatic revival turned off.
    ///
    /// Source: reference server, the `stat` generator (`!IsPartnerAutoRelive ? 128`).
    pub const PARTNER_AUTO_REVIVE_OFF: u32 = 128;

    /// The option bits of the automatic revivals of pets and partners (`true`: on).
    #[must_use]
    pub const fn auto_revive_bits(pets: bool, partners: bool) -> u32 {
        (if pets { 0 } else { Self::PET_AUTO_REVIVE_OFF }) | (if partners { 0 } else { Self::PARTNER_AUTO_REVIVE_OFF })
    }
}

/// `gop <option> <on>`, client to server: an option of the game's option menu turned on (`1`) or off (`0`).
///
/// Source: reference server, the character option packet and its option numbers.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "gop")]
pub struct OptionToggle {
    /// The option ([`OptionToggle::PET_AUTO_REVIVE`], ...).
    pub option: u8,
    /// On.
    pub on: bool,
}

impl OptionToggle {
    /// A fallen pet revived by a saver.
    pub const PET_AUTO_REVIVE: u8 = 6;
    /// A fallen partner revived by a saver.
    pub const PARTNER_AUTO_REVIVE: u8 = 7;
}

/// `sc`, server to client: the fighting statistics of the character window.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "sc")]
pub struct Statistics {
    /// The kind of the main attack (`0` melee, `1` ranged, `2` magic; by class).
    pub main_attack_type: u8,
    /// The main weapon's upgrade.
    pub main_weapon_upgrade: u8,
    /// The main attack's least damage.
    pub main_min_damage: i32,
    /// The main attack's most damage.
    pub main_max_damage: i32,
    /// The main attack's hit rate.
    pub main_hit_rate: i32,
    /// The main attack's critical chance.
    pub main_critical_chance: i32,
    /// The main attack's critical damage.
    pub main_critical_damage: i32,
    /// The kind of the secondary attack.
    pub secondary_attack_type: u8,
    /// The secondary weapon's upgrade.
    pub secondary_weapon_upgrade: u8,
    /// The secondary attack's least damage.
    pub secondary_min_damage: i32,
    /// The secondary attack's most damage.
    pub secondary_max_damage: i32,
    /// The secondary attack's hit rate.
    pub secondary_hit_rate: i32,
    /// The secondary attack's critical chance.
    pub secondary_critical_chance: i32,
    /// The secondary attack's critical damage.
    pub secondary_critical_damage: i32,
    /// The armour's upgrade.
    pub armor_upgrade: u8,
    /// The defence against melee attacks.
    pub melee_defense: i32,
    /// The dodge against melee attacks.
    pub melee_dodge: i32,
    /// The defence against ranged attacks.
    pub ranged_defense: i32,
    /// The dodge against ranged attacks.
    pub ranged_dodge: i32,
    /// The defence against magic.
    pub magic_defense: i32,
    /// The fire resistance.
    pub fire_resistance: i32,
    /// The water resistance.
    pub water_resistance: i32,
    /// The light resistance.
    pub light_resistance: i32,
    /// The shadow resistance.
    pub shadow_resistance: i32,
}

/// `p_sex`, server to client: the player's own gender after a change (`player.gender`); the client redraws its
/// character window.
///
/// Source: reference server, the gender packet (`p_sex <gender>`), sent by its `sex` command after `eq`.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "p_sex")]
pub struct GenderChanged {
    /// The gender now.
    #[packet(as = u8)]
    pub gender: Gender,
}

/// `char_sc`, server to client: the size an entity is drawn at (a player's normal size is
/// [`CharacterScale::PLAYER_NORMAL`], a monster's, NPC's or companion's 10).
///
/// Source: reference server, the scale packet (`char_sc <type> <id> <size>`), to the map by its `size` command and to
/// the joiner at a map join; the player entity's size 100 by default, the other entities' 10.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "char_sc")]
pub struct CharacterScale {
    /// The entity.
    pub entity: EntityRef,
    /// Its size.
    pub size: u8,
}

impl CharacterScale {
    /// A player's size when nothing changed it (the `size` field of `in` and `c_mode` too).
    pub const PLAYER_NORMAL: u8 = 100;
}

/// `guri 15 <zoom> 0 0`, server to client: the camera zoom (`player.zoom`); `0` is the client's own.
///
/// Source: reference server, the zoom refresh (guri type 15 with the zoom as argument and two zeros), sent by its
/// `zoom` command and at every map join.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "guri")]
pub struct CameraZoom {
    /// Always [`CameraZoom::KIND`].
    pub kind: u8,
    /// The zoom.
    pub zoom: u8,
    /// Always `0`; meaning unknown.
    pub unknown_2: u8,
    /// Always `0`; meaning unknown.
    pub unknown_3: u8,
}

impl CameraZoom {
    /// The guri type of the zoom.
    pub const KIND: u8 = 15;

    /// The zoom `zoom`.
    #[must_use]
    pub const fn new(zoom: u8) -> Self {
        Self {
            kind: Self::KIND,
            zoom,
            unknown_2: 0,
            unknown_3: 0,
        }
    }
}
