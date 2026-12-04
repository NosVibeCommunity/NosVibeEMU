//! The map join slots that draw the joiner's own character and its map (`docs/spec/world/entry.md` §2).
//!
//! Each contributor sends one packet to the player who joins. What the world does not hold yet (experience,
//! reputation, equipment, statistics) is sent as the reference server sends it for a level-1 character of the class
//! without items (plan D29); `entry.md` lists each such value as an open question until its system exists.

use crate::Reads;
use content::{MapAttributesRef, View};
use game_api::{Ctx, Location, Player, PlayerKey};
use ids::Class;
use packets::entity::EntityRef;
use packets::movement::Condition;
use packets::world::{
    Appearance, CharacterInfo, CharacterMode, ClientMap, EquippedItems, Levels, MapArrival, PaddedUpgradeRarity,
    Statistics, UpgradeRarity, Vitals, WornItems,
};

/// The size a character is drawn at unless something changed it (reference server: player entity's default size).
pub const DEFAULT_SIZE: u8 = 100;

/// The direction `at` always gives (reference server: `at` generation, which never sets it).
pub const ARRIVAL_DIRECTION: u8 = 2;

/// The experience level 1 needs (reference server: character algorithm, level experience table).
pub const LEVEL_1_XP: u64 = 300;

/// The job experience job level 1 needs: an adventurer's below job level 20, and everyone else's (reference server:
/// character algorithm, job experience tables).
pub const JOB_LEVEL_1_XP: (u32, u32) = (2200, 14_500);

/// The experience hero level 0 and 1 need (reference server: character algorithm, hero experience table).
pub const HERO_LEVEL_1_XP: u32 = 1_068_540;

/// The reputation icon of a character whose rank the reputation table does not give: `0` (reference server: the
/// icon is the rank of the reputation table, `0` when no rank matches; the table is game data of a later phase).
pub const REPUTATION_ICON: i16 = 0;

/// `c_info`: who the character is.
///
/// Source: reference server, `c_info` generation.
pub fn send_info(ctx: &mut Ctx<'_>, player: PlayerKey) {
    ctx.send_with(player, |world, out| {
        let Some(p) = world.player(player) else {
            return;
        };
        out.packet(&CharacterInfo {
            name: &p.name,
            unknown_1: "-",
            group: Default::default(),
            family: Default::default(),
            family_name: "-",
            character: p.character(),
            authority: if p.role().is_game_master() { 3 } else { 0 },
            gender: p.appearance.gender,
            hair_style: p.appearance.hair_style,
            hair_color: p.appearance.hair_color,
            class: p.appearance.class,
            reputation_icon: REPUTATION_ICON,
            compliment: 0,
            morph: 0,
            invisible: p.flags.invisible,
            family_level: 0,
            specialist_upgrade: 0,
            morph_upgrade: 0,
            arena_winner: 0,
        });
    });
}

/// `c_mode`: the form the character is drawn as, its own.
///
/// Source: reference server, `c_mode` generation.
pub fn send_mode(ctx: &mut Ctx<'_>, player: PlayerKey) {
    let Some(character) = ctx.player(player).map(|p| p.character()) else {
        return;
    };
    ctx.send(
        player,
        &CharacterMode {
            entity: EntityRef::player(character),
            morph: 0,
            morph_upgrade: 0,
            morph_upgrade_2: 0,
            arena_winner: 0,
            size: DEFAULT_SIZE,
            wings_morph: 0,
        },
    );
}

/// `equip`: the equipment window, empty.
///
/// Source: reference server, `equip` generation ("refresh equipment").
pub fn send_equipment(ctx: &mut Ctx<'_>, player: PlayerKey) {
    ctx.send(
        player,
        &EquippedItems {
            main_weapon: UpgradeRarity::NONE,
            armor: UpgradeRarity::NONE,
            items: None,
        },
    );
}

/// `lev`: the levels, with no experience yet and the maxima of the first level (plan D29).
///
/// Source: reference server, `lev` generation ("refresh level").
pub fn send_levels(ctx: &mut Ctx<'_>, player: PlayerKey) {
    let Some(p) = ctx.player(player) else {
        return;
    };
    let packet = Levels {
        level: p.levels.level,
        level_xp: 0,
        job_level: p.levels.job,
        job_level_xp: 0,
        level_xp_max: LEVEL_1_XP,
        job_level_xp_max: job_level_xp_max(p),
        reputation: 0,
        cp: 0,
        hero_level_xp: 0,
        hero_level: p.levels.hero,
        hero_level_xp_max: HERO_LEVEL_1_XP,
        unknown_11: 0,
    };
    ctx.send(player, &packet);
}

/// `stat`: hit and mana points, the stored ones as both current and maximum until stat sheets exist (plan D29).
///
/// Source: reference server, `stat` generation ("refresh stat").
pub fn send_vitals(ctx: &mut Ctx<'_>, player: PlayerKey) {
    let Some(p) = ctx.player(player) else {
        return;
    };
    let packet = Vitals {
        hp: p.hp,
        hp_max: p.hp,
        mp: p.mp,
        mp_max: p.mp,
        transformed: false,
        options: 0,
    };
    ctx.send(player, &packet);
}

/// `at`: the map to load (the client map it is drawn as) and the cell the character stands on.
///
/// Source: reference server, `at` generation.
pub fn send_arrival(ctx: &mut Ctx<'_>, player: PlayerKey) {
    let view = ctx.view::<Reads>();
    let Some((p, at, map)) = standing(ctx, view, player) else {
        return;
    };
    let Some(client_map) = view.client_map(at.map) else {
        return;
    };
    let packet = MapArrival {
        character: p.character(),
        map: client_map,
        x: at.cell.x,
        y: at.cell.y,
        direction: ARRIVAL_DIRECTION,
        gm_flag: gm_flag(p),
        music: map.music(),
        unknown_7: -1,
    };
    ctx.send(player, &packet);
}

/// `cond`: the character may move and attack, at its speed.
///
/// Source: reference server, `cond` generation. It sends `cond` twice in a row here and once more after the party
/// information; once carries the same (`entry.md`, open questions).
pub fn send_condition(ctx: &mut Ctx<'_>, player: PlayerKey) {
    let Some(p) = ctx.player(player) else {
        return;
    };
    let packet = Condition {
        entity: EntityRef::player(p.character()),
        cannot_attack: false,
        cannot_move: false,
        speed: p.speed,
    };
    ctx.send(player, &packet);
}

/// `eq`: the character's look, without items.
///
/// Source: reference server, `eq` generation (`gm_mode` 2 for a game master, 6 for an invisible one).
pub fn send_look(ctx: &mut Ctx<'_>, player: PlayerKey) {
    let Some(p) = ctx.player(player) else {
        return;
    };
    let gm_mode = match (p.role().is_game_master(), p.flags.invisible) {
        (false, _) => 0,
        (true, false) => 2,
        (true, true) => 6,
    };
    let packet = Appearance {
        character: p.character(),
        gm_mode,
        gender: p.appearance.gender,
        hair_style: p.appearance.hair_style,
        hair_color: p.appearance.hair_color,
        class: p.appearance.class,
        worn: WornItems::default(),
        main_weapon: PaddedUpgradeRarity(UpgradeRarity::NONE),
        armor: PaddedUpgradeRarity(UpgradeRarity::NONE),
    };
    ctx.send(player, &packet);
}

/// `c_map`: the name of the map entered.
///
/// Source: reference server, `c_map` generation (`entering` = 1 on a join).
pub fn send_map_name(ctx: &mut Ctx<'_>, player: PlayerKey) {
    let view = ctx.view::<Reads>();
    let Some((_, _, map)) = standing(ctx, view, player) else {
        return;
    };
    let packet = ClientMap {
        unknown_0: 0,
        name_id: map.name_id(),
        entering: true,
    };
    ctx.send(player, &packet);
}

/// `sc`: the statistics window: the class's attack kinds and the statistics of a level-1 character of the class
/// without items (plan D29; [`level_one_statistics`]), whatever its level, until stat sheets exist (`entry.md`, open
/// questions).
///
/// Source: reference server, `sc` generation ("refresh stat char"), attack kinds by class.
pub fn send_statistics(ctx: &mut Ctx<'_>, player: PlayerKey) {
    let Some(class) = ctx.player(player).map(|p| p.appearance.class) else {
        return;
    };
    ctx.send(player, &level_one_statistics(class));
}

/// What `sc` shows for a level-1 character of `class` with no item, no specialist card, no passive skill and no buff.
///
/// Source: reference server, battle entity algorithm (base statistic): each statistic at level `l` is
/// `l + 9 + floor((l - 1) * rate / 10)` (hit rate at range twice that, defences half of it, rounded down) plus a
/// class bonus; at level 1 the rate term is 0, so a statistic is 10 (20, 5) plus the bonus. Which statistic is the
/// main and which the secondary weapon's follows the class (player entity: damage, hit rate); a mage's main hit
/// rate, critical chance and critical damage are 0, and so is every critical value and resistance without items.
/// The bonuses (melee attack, melee hit, ranged attack, ranged hit, magic attack, melee defence, melee dodge, ranged
/// defence, ranged dodge, magic defence): adventurer none; swordsman melee hit 15; archer melee hit 15, ranged attack
/// 50, ranged hit 15, melee dodge 10, ranged dodge 10; mage melee dodge 10, ranged defence 20; martial artist ranged
/// attack 20, melee dodge 20, ranged defence 10, ranged dodge 10.
#[must_use]
pub const fn level_one_statistics(class: Class) -> Statistics {
    // (melee attack, ranged attack, magic attack, melee hit, ranged hit, melee defence, melee dodge, ranged defence,
    // ranged dodge, magic defence) at level 1.
    let (
        melee,
        ranged,
        magic,
        melee_hit,
        ranged_hit,
        melee_defense,
        melee_dodge,
        ranged_defense,
        ranged_dodge,
        magic_defense,
    ) = match class {
        Class::Adventurer => (10, 10, 10, 10, 20, 5, 10, 5, 10, 5),
        Class::Swordsman => (10, 10, 10, 25, 20, 5, 10, 5, 10, 5),
        Class::Archer => (10, 60, 10, 25, 35, 5, 20, 5, 20, 5),
        Class::Mage => (10, 10, 10, 10, 20, 5, 20, 25, 10, 5),
        Class::MartialArtist => (10, 30, 10, 10, 20, 5, 30, 15, 20, 5),
    };
    // (main damage, main hit rate, secondary damage, secondary hit rate).
    let (main, main_hit, secondary, secondary_hit) = match class {
        Class::Adventurer | Class::MartialArtist => (melee, melee_hit, ranged, melee_hit),
        Class::Swordsman => (melee, melee_hit, ranged, ranged_hit),
        Class::Archer => (ranged, ranged_hit, melee, melee_hit),
        Class::Mage => (magic, 0, ranged, ranged_hit),
    };
    let (main_attack_type, secondary_attack_type) = attack_types(class);
    Statistics {
        main_attack_type,
        main_min_damage: main,
        main_max_damage: main,
        main_hit_rate: main_hit,
        secondary_attack_type,
        secondary_min_damage: secondary,
        secondary_max_damage: secondary,
        secondary_hit_rate: secondary_hit,
        melee_defense,
        melee_dodge,
        ranged_defense,
        ranged_dodge,
        magic_defense,
        ..NO_STATISTICS
    }
}

/// The main and secondary attack kinds of a class (`0` melee, `1` ranged, `2` magic).
///
/// Source: reference server, `sc` generation (a martial artist matches none of its cases: `0`, `0`).
#[must_use]
pub const fn attack_types(class: Class) -> (u8, u8) {
    match class {
        Class::Adventurer | Class::Swordsman => (0, 1),
        Class::Archer => (1, 0),
        Class::Mage => (2, 1),
        Class::MartialArtist => (0, 0),
    }
}

/// `2` for a game master, `0` otherwise, as `at` and `in` carry it (reference server: `at` and `in` generation).
#[must_use]
pub fn gm_flag(player: &Player) -> u8 {
    if player.role().is_game_master() { 2 } else { 0 }
}

/// The job experience the first job level needs: an adventurer's table below job level 20, the others' otherwise
/// (reference server: `lev` generation).
fn job_level_xp_max(player: &Player) -> u32 {
    let (adventurer, other) = JOB_LEVEL_1_XP;
    if player.appearance.class == Class::Adventurer && player.levels.job < 20 {
        adventurer
    } else {
        other
    }
}

/// The player, where it stands and its map's definition, when it stands on a map of the content.
fn standing<'c, 'w>(
    ctx: &'w Ctx<'_>,
    view: View<'c, Reads>,
    key: PlayerKey,
) -> Option<(&'w Player, Location, MapAttributesRef<'c>)> {
    let player = ctx.player(key)?;
    let at = player.location()?;
    let map = view.map(at.map)?;
    Some((player, at, map))
}

/// `sc` with every number 0.
const NO_STATISTICS: Statistics = Statistics {
    main_attack_type: 0,
    main_weapon_upgrade: 0,
    main_min_damage: 0,
    main_max_damage: 0,
    main_hit_rate: 0,
    main_critical_chance: 0,
    main_critical_damage: 0,
    secondary_attack_type: 0,
    secondary_weapon_upgrade: 0,
    secondary_min_damage: 0,
    secondary_max_damage: 0,
    secondary_hit_rate: 0,
    secondary_critical_chance: 0,
    secondary_critical_damage: 0,
    armor_upgrade: 0,
    melee_defense: 0,
    melee_dodge: 0,
    ranged_defense: 0,
    ranged_dodge: 0,
    magic_defense: 0,
    fire_resistance: 0,
    water_resistance: 0,
    light_resistance: 0,
    shadow_resistance: 0,
};
