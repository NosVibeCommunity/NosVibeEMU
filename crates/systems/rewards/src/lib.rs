//! Experience, levels, drops and gold (task 5.8; `docs/spec/rewards/experience.md`, `drops.md`).
//!
//! - [`experience`]: the experience a kill gives (the rules, pure: [`experience::kill_experience`],
//!   [`experience::add`]), given on a monster's `Died` to its killer and its owner; level ups and their packets
//!   (`levelup`, `msg`, `eff`, HP and MP through combat's heal path, `LevelChanged`), `lev` at every map join and after
//!   every gain.
//! - [`drops`]: a kill's gold and items rolled (the monster's list, the map's list, the level penalty, rates) and laid
//!   on the ground for their owner.
//! - [`ground`]: the items on an instance's ground: `drop` when one falls, `in 9` at a map join, at most
//!   `[ground] per_instance` (the oldest goes), gone after `lifetime_ms` (the map tick). Picking up is the inventory's.
//! - [`companions`] (task 6.6): a kill's part for the owner's companions: the team's multiplier on the owner's
//!   experience, each living team member's share into its own table (never past its owner's level), a partner card's
//!   agility.
//! - [`commands`]: `player.level` (`$level`), `player.xp` (`$xp`).
//!
//! - [`shared`] (task 8.4, D161): a grouped kill: each drop's owner by the group's share mode (by order over the
//!   members on the instance, or the killer for everyone) with the group's yellow line, and the experience split
//!   between the members on the instance (`progression.toml` `[groups]`).
//!
//! A companion's kill is its owner's (D120). The rewards are the first damager's, as the reference server's are
//! (`docs/spec/combat/hits.md` §5); in a group they are shared ([`shared`], [`drops::owner`] the seam, D104).
//!
//! Every rule reads its numbers at use (`progression.toml`, the monster's definition, the drop lists). A ground
//! item's deadlines are data (`dropped_at`), read by the map tick: no timer, so a recording replays them.

pub mod commands;
pub mod companions;
pub mod drops;
pub mod economy;
pub mod experience;
pub mod ground;
pub mod shared;

use game_api::{Ctx, EventKind, MapJoinSlot, PlayerKey, Registrar, WorldEntrySlot};
use packets::rewards::Gold;

/// The system's name in the registry.
pub const NAME: &str = "rewards";

content::declare_reads!(
    /// What the rewards read, every part at use: live state keeps numbers only (experience, gold, ground items).
    pub struct Reads {
        Progression: ReadAtUse, // the tables, the penalty, rates, gold, the drop penalty, the ground's limits
        Monsters: ReadAtUse,    // a monster's level, race, experience and job experience
        Drops: ReadAtUse,       // the monster's and the map's drop lists
        MapAttributes: ReadAtUse, // whether a map is a base map (gold)
        MapGrid: ReadAtUse,     // the walkable cells a drop lands on
        SpecialistRules: ReadAtUse, // a card's experience tables, low-level multipliers, the character's job share
        ItemStats: ReadAtUse,   // a card's experience table (`specialist.xp_table`)
        CompanionRules: ReadAtUse, // the team's multipliers, the companions' shares and tables, agility
        Skills: ReadAtUse,      // the learned skills' class point costs (`lev`)
        ItemAttributes: ReadAtUse, // a shared drop's item name (its text key)
        Texts: ReadAtUse,       // the item's name in a group's drop line
    }
);

/// Registers the rewards system: its reads, its slots, its subscriber, its tick and its commands.
pub fn register(r: &mut Registrar<'_>) {
    r.reads::<Reads>();

    r.world_entry(WorldEntrySlot::Gold, send_gold);
    r.map_join(MapJoinSlot::Level, experience::send_levels);
    r.map_join(MapJoinSlot::GroundItems, ground::send_ground);

    r.on(EventKind::Died, drops::on_died);
    // `lev` shows the card's level while transformed (D112).
    r.on(EventKind::Transformed, experience::on_form_changed);
    r.on(EventKind::TurnedBack, experience::on_form_changed);
    r.on(EventKind::ClassChanged, experience::on_form_changed);
    r.on(EventKind::SkillsTaught, experience::on_form_changed);
    r.on(EventKind::ItemChanged, experience::on_card_changed);

    r.tick(ground::tick);

    commands::register(r);
    r.command(drops::DROP);
    r.command(drops::CLEAR);
}

/// `gold`: the gold the player carries (no bank yet: `0`).
///
/// Source: reference server, the gold packet at character load and after every change of gold.
pub fn send_gold(ctx: &mut Ctx<'_>, player: PlayerKey) {
    let Some(gold) = ctx.player(player).map(|p| p.progress().gold()) else {
        return;
    };
    ctx.send(player, &Gold { gold, bank: 0 });
}
