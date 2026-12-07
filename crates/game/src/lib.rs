//! The game: every system, in one list (decision D17 in `docs/plan/phase-2.md`). `server` and `testkit` both build
//! their shards on [`registry`], so the simulator runs the same systems as the server.
//!
//! Adding a system: a normal dependency in `Cargo.toml` and one line in [`SYSTEMS`]; `xtask deps-check` fails when a
//! system of the workspace is not a dependency here. The order of the list is the order of event subscribers and
//! ticks.

use game_api::{Register, Registry, RegistryBuilder, RegistryErrors};

/// Every system, by name, with its registration function, in the order they run.
///
/// Phase 2's systems joined in tasks 2.6–2.9 (`presence`, `movement`, `portals`, `chat`); Phase 4's `inventory` in
/// task 4.5; Phase 5's `monsters` in task 5.2 and `combat` in task 5.6 (after `stats`, so a sheet a change rebuilds
/// is current when combat reads it; after `monsters`, so a monster's AI has seen a hit before combat's death of it);
/// `rewards` in task 5.8 and `buffs` in task 5.7 (after `combat`: a death's buffs end once combat has dealt with the
/// death); Phase 6's `specialists` in task 6.2 (after `presence`, so a transformation's `c_mode` comes before its
/// animation and effect), moved after `rewards` in task 6.3 (the sheet, the card's skills and `lev` come before its
/// animation and effect, and turning back ends with the cooldown's `sd`); `companions` in task 6.4 (after `presence`,
/// so a joiner's mates are drawn after its `in`; before `stats` and `combat`, which follow a mate's arrival and its
/// record's changes); Phase 7's `npcs` in task 7.3 (after `monsters`, whose NPCs it talks for), `shops` in task 7.4
/// (after `npcs`, which runs its crafting kind) and `upgrades` in task 7.5 (after `shops`; it reads `npcs`' windows);
/// Phase 8's `groups` (task 8.4: leaves a group on `LeavingWorld` after other systems, and sends `pidx` after the
/// joiner's map is drawn), `chat` and `friends` (task 8.3: answer players' lines and the realm), `families` (task
/// 8.5: after `upgrades`, whose events it logs, and `friends`), `mail` (task 8.6: notes and parcels, answers the
/// realm), `bazaar` (task 8.8: after `inventory`, whose item information it embeds through the registry), `trade`
/// (task 8.7: last, so a side that leaves its map or the world ends its trade after the other systems have seen it
/// go).
pub const SYSTEMS: &[(&str, Register)] = &[
    (system_presence::NAME, system_presence::register),
    (system_movement::NAME, system_movement::register),
    (system_portals::NAME, system_portals::register),
    (system_inventory::NAME, system_inventory::register),
    (system_companions::NAME, system_companions::register),
    (system_stats::NAME, system_stats::register),
    (system_monsters::NAME, system_monsters::register),
    (system_npcs::NAME, system_npcs::register),
    (system_shops::NAME, system_shops::register),
    (system_upgrades::NAME, system_upgrades::register),
    (system_combat::NAME, system_combat::register),
    (system_rewards::NAME, system_rewards::register),
    (system_specialists::NAME, system_specialists::register),
    (system_buffs::NAME, system_buffs::register),
    (system_groups::NAME, system_groups::register),
    (system_chat::NAME, system_chat::register),
    (system_friends::NAME, system_friends::register),
    (system_families::NAME, system_families::register),
    (system_mail::NAME, system_mail::register),
    (system_bazaar::NAME, system_bazaar::register),
    (system_trade::NAME, system_trade::register),
];

/// The registry of every system, checked (the engine's own content declarations come first).
///
/// # Errors
/// [`RegistryErrors`] when two systems claim the same packet, slot, command or placement (a bug in a system).
pub fn registry() -> Result<Registry, RegistryErrors> {
    builder().build()
}

/// A registry builder with every system added, for a caller that registers more before building: the server adds
/// the world's commands, whose state is the runtime's (`docs/spec/toolkit/commands.md`).
#[must_use]
pub fn builder() -> RegistryBuilder {
    let mut builder = RegistryBuilder::new();
    for &(name, register) in SYSTEMS {
        builder.add(name, register);
    }
    builder
}
