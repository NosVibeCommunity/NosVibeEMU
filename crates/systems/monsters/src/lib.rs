//! Monsters and NPCs on maps (task 5.2, `docs/spec/monsters/entities.md` and `placement.md`).
//!
//! - [`spawning`]: an instance's placements come to life when it opens (`InstanceOpened`, before its first join): each
//!   monster and NPC on its spawn cell with full HP and MP; a monster that leaves for good (`DespawnMonster`, raised by
//!   combat after a death) is taken off and told to the instance (`out`), and its placement's respawn is listed, due
//!   after its respawn time; the map tick brings back what is due (`in 3`). A warm map does not tick: what fell due
//!   comes back at its first tick once a player is on it again (D82).
//! - [`listing`]: the map join slots of monsters (`in 3`) and NPCs (`in 2`), sent after the players present.
//! - [`reconcile`]: reloads of living monsters. A placement removed takes its monster away (`out`), one added comes to
//!   life, one whose monster, cell, direction or (an NPC's) dialog changed is replaced (`out`, `in`); a monster
//!   definition changed keeps the monsters of earlier maxima with their share of HP and MP on the new ones; a grid
//!   change moves what stands or returns on a blocked cell (dropping its route) and takes away what has no cell left.
//!   A placement that cannot come to life keeps a respawn due. Each with its checker.
//! - [`commands`]: `monster.spawn` (`$mob`): monsters around a game master that never respawn.
//!
//! - [`ai`]: on the map tick, after the respawns, every monster and NPC whose think is due thinks: wander, notice,
//!   chase the nearest attacker, attack (`MonsterAttacks`), give up and return; a hit taken (`Damaged`) adds the
//!   attacker; the first player of an instance spreads the thinks that fell due while it was warm
//!   (`docs/spec/monsters/ai.md`).
//!
//! **No allocation per tick once warm**: the due check reads the first respawn of the instance's list, a think reads
//! the spatial index through a callback and searches paths in the shard's scratch, and packets go through the engine's
//! buffers.

pub mod ai;
pub mod commands;
pub mod listing;
pub mod reconcile;
pub mod spawning;

use content::reload::ContentPart;
use game_api::{EventKind, MapJoinSlot, Registrar};

/// The system's name in the registry.
pub const NAME: &str = "monsters";

content::declare_reads!(
    /// What the monsters system reads. Placements, monster definitions and grids decide the living monsters it
    /// keeps, so it reconciles all three: a monster stands for its placement, with its kind's maxima, on a walkable
    /// cell.
    pub struct Reads {
        Spawns: Reconcile,      // the living monsters and NPCs of each placement, their respawns
        Monsters: Reconcile,    // their HP and MP maxima (the shared sheets), their respawn time
        MapGrid: Reconcile,     // the cells they stand on
        Progression: ReadAtUse, // the AI's timings and distances (`[ai]`)
        Skills: ReadAtUse,      // a monster skill's range
        Shops: Reconcile,       // an NPC's shop sign, sent with its `in` (D135): a changed shop is drawn again
        Texts: ReadAtUse,       // a monster's name in `monster.spawn`'s and `monster.search`'s answers
    }
);

/// Registers the monsters system: its reads and reconcilers, the instance-open, despawn and tick handlers, the map
/// join slots of monsters and NPCs, and `monster.spawn`.
pub fn register(r: &mut Registrar<'_>) {
    r.reads::<Reads>();
    r.reconcile(
        ContentPart::Spawns,
        reconcile::reconcile_spawns,
        Some(reconcile::check_spawns),
    );
    r.reconcile(
        ContentPart::Monsters,
        reconcile::reconcile_monsters,
        Some(reconcile::check_monsters),
    );
    r.reconcile(
        ContentPart::MapGrid,
        reconcile::reconcile_grid,
        Some(reconcile::check_grid),
    );

    r.reconcile(ContentPart::Shops, reconcile::reconcile_shops, None);

    r.on(EventKind::InstanceOpened, spawning::populate);
    r.on(EventKind::DespawnMonster, spawning::despawn);
    r.on(EventKind::Damaged, ai::damaged);
    r.on(EventKind::JoinedMap, ai::woke);
    r.tick(spawning::tick);

    r.map_join(MapJoinSlot::Monsters, listing::send_monsters);
    r.map_join(MapJoinSlot::Npcs, listing::send_npcs);

    r.command(commands::SPAWN);
    r.command(commands::SEARCH);
}
