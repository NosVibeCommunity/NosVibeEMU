//! The tests of `game`: the registry of every system builds.

/// Every reader's policy for each part it reads is the one of the policy table (`docs/plan/phase-3.md`, "Views: only
/// the declared parts compile"): the policy is the reader's (D37), `Reconcile` only where the reader keeps derived
/// state. Parts and policies by name: `game` depends on the systems and `game-api` only.
#[test]
fn the_registry_of_every_system_builds_with_the_policy_of_each_reader() {
    let registry = game::registry().unwrap();
    assert_eq!(registry.systems().len(), game::SYSTEMS.len());
    let mut declared: Vec<(&str, String, String)> = registry
        .reads()
        .iter()
        .map(|(reader, declaration)| {
            (
                *reader,
                format!("{:?}", declaration.part),
                format!("{:?}", declaration.policy),
            )
        })
        .collect();
    declared.sort_unstable();
    let mut expected: Vec<(&str, String, String)> = [
        (game_api::ENGINE, "MapGrid", "Reconcile"),
        (game_api::ENGINE, "MapAttributes", "Reconcile"),
        (game_api::ENGINE, "WorldSettings", "ReadAtUse"),
        (game_api::ENGINE, "BaseSpeed", "ReadAtUse"),
        (game_api::ENGINE, "Spawns", "ReadAtUse"),
        (game_api::ENGINE, "Dialogs", "ReadAtUse"),
        (game_api::ENGINE, "Shops", "ReadAtUse"), // an NPC sign's services (council P7A N1)
        (game_api::ENGINE, "ItemStats", "ReadAtUse"), // a stored card's destroyed mark on entering (PR #19 B2)
        (system_presence::NAME, "MapGrid", "ReadAtUse"),
        (system_presence::NAME, "MapAttributes", "ReadAtUse"),
        (system_presence::NAME, "WorldSettings", "ReadAtUse"),
        (system_presence::NAME, "ItemStats", "ReadAtUse"),
        (system_presence::NAME, "ItemAttributes", "ReadAtUse"),
        (system_movement::NAME, "MapGrid", "ReadAtUse"),
        (system_movement::NAME, "WorldSettings", "ReadAtUse"),
        (system_portals::NAME, "Portals", "Reconcile"),
        (system_portals::NAME, "WorldSettings", "ReadAtUse"),
        (system_inventory::NAME, "ItemStats", "ReadAtUse"),
        (system_inventory::NAME, "ItemAttributes", "ReadAtUse"),
        (system_inventory::NAME, "Runes", "ReadAtUse"),
        (system_inventory::NAME, "Shells", "ReadAtUse"),
        (system_inventory::NAME, "Cellons", "ReadAtUse"),
        (system_inventory::NAME, "Tattoos", "ReadAtUse"),
        (system_inventory::NAME, "Progression", "ReadAtUse"),
        (system_inventory::NAME, "Texts", "ReadAtUse"),
        (system_stats::NAME, "ItemStats", "Reconcile"),
        (system_stats::NAME, "Shells", "Reconcile"),
        (system_stats::NAME, "Runes", "Reconcile"),
        (system_stats::NAME, "Cellons", "Reconcile"),
        (system_stats::NAME, "Skills", "Reconcile"),
        (system_stats::NAME, "Tattoos", "Reconcile"),
        (system_stats::NAME, "BaseStats", "Reconcile"),
        (system_stats::NAME, "BaseSpeed", "Reconcile"),
        (system_stats::NAME, "Texts", "ReadAtUse"),
        (system_stats::NAME, "Cards", "ReadAtUse"),
        (system_stats::NAME, "Monsters", "ReadAtUse"),
        (system_monsters::NAME, "Spawns", "Reconcile"),
        (system_monsters::NAME, "Monsters", "Reconcile"),
        (system_monsters::NAME, "MapGrid", "Reconcile"),
        (system_monsters::NAME, "Progression", "ReadAtUse"),
        (system_monsters::NAME, "Skills", "ReadAtUse"),
        (system_monsters::NAME, "Shops", "Reconcile"),
        (system_monsters::NAME, "Texts", "ReadAtUse"),
        (system_npcs::NAME, "Spawns", "ReadAtUse"),
        (system_npcs::NAME, "Dialogs", "ReadAtUse"),
        (system_npcs::NAME, "Shops", "ReadAtUse"),
        (system_npcs::NAME, "Recipes", "ReadAtUse"),
        (system_shops::NAME, "Shops", "ReadAtUse"),
        (system_shops::NAME, "Recipes", "ReadAtUse"),
        (system_shops::NAME, "ItemStats", "ReadAtUse"),
        (system_shops::NAME, "ItemAttributes", "ReadAtUse"),
        (system_shops::NAME, "Skills", "ReadAtUse"),
        (system_shops::NAME, "WorldSettings", "ReadAtUse"),
        (system_shops::NAME, "Texts", "ReadAtUse"),
        (system_upgrades::NAME, "ItemStats", "ReadAtUse"),
        (system_upgrades::NAME, "ItemAttributes", "ReadAtUse"),
        (system_upgrades::NAME, "UpgradeRules", "ReadAtUse"),
        (system_upgrades::NAME, "Cellons", "ReadAtUse"),
        (system_upgrades::NAME, "Texts", "ReadAtUse"),
        (system_upgrades::NAME, "Shells", "ReadAtUse"),
        (system_upgrades::NAME, "Runes", "ReadAtUse"), // rune carving (task 7.6)
        (system_upgrades::NAME, "Tattoos", "ReadAtUse"), // tattoos (task 7.6)
        (system_upgrades::NAME, "Skills", "ReadAtUse"), // a tattoo skill's name (task 7.6)
        (system_upgrades::NAME, "SpecialistRules", "ReadAtUse"), // the card upgrade, perfection, wings, gems (task 7.7)
        (system_combat::NAME, "Skills", "Reconcile"),
        (system_combat::NAME, "ItemAttributes", "Reconcile"),
        (system_combat::NAME, "Monsters", "ReadAtUse"),
        (system_combat::NAME, "Formula", "ReadAtUse"),
        (system_combat::NAME, "Progression", "ReadAtUse"),
        (system_combat::NAME, "WorldSettings", "ReadAtUse"),
        (system_combat::NAME, "MapGrid", "ReadAtUse"),
        (system_combat::NAME, "Texts", "ReadAtUse"),
        (system_combat::NAME, "Cards", "ReadAtUse"),
        (system_combat::NAME, "CompanionRules", "ReadAtUse"), // a ranked partner card skill (council P6B T6)
        (system_combat::NAME, "SpecialistRules", "ReadAtUse"), // the dragon blessing's breath (council P7B U9)
        (system_rewards::NAME, "Progression", "ReadAtUse"),
        (system_rewards::NAME, "Monsters", "ReadAtUse"),
        (system_rewards::NAME, "Drops", "ReadAtUse"),
        (system_rewards::NAME, "MapAttributes", "ReadAtUse"),
        (system_rewards::NAME, "MapGrid", "ReadAtUse"),
        (system_rewards::NAME, "SpecialistRules", "ReadAtUse"),
        (system_rewards::NAME, "ItemStats", "ReadAtUse"),
        (system_rewards::NAME, "CompanionRules", "ReadAtUse"),
        (system_rewards::NAME, "Skills", "ReadAtUse"), // the class points in `lev` (council P7A N7)
        (system_chat::NAME, "SocialRules", "ReadAtUse"),
        (system_chat::NAME, "WorldSettings", "ReadAtUse"),
        (system_friends::NAME, "SocialRules", "ReadAtUse"),
        // The family rules give the members' bonuses and capacities: each summary is worked out again (task 8.5).
        (system_families::NAME, "FamilyRules", "Reconcile"),
        (system_families::NAME, "SocialRules", "ReadAtUse"),
        (system_families::NAME, "ItemAttributes", "Reconcile"),
        (system_families::NAME, "ItemStats", "ReadAtUse"),
        (system_families::NAME, "Shops", "ReadAtUse"),
        (system_mail::NAME, "SocialRules", "ReadAtUse"),
        (system_mail::NAME, "ItemAttributes", "ReadAtUse"),
        (system_mail::NAME, "ItemStats", "ReadAtUse"),
        (system_mail::NAME, "Texts", "ReadAtUse"),
        (system_buffs::NAME, "Cards", "ReadAtUse"),
        (system_buffs::NAME, "Monsters", "ReadAtUse"),
        (system_buffs::NAME, "SpecialistRules", "ReadAtUse"),
        (system_buffs::NAME, "Texts", "ReadAtUse"),
        (system_inventory::NAME, "Skills", "ReadAtUse"),
        (system_inventory::NAME, "SpecialistRules", "ReadAtUse"),
        (system_inventory::NAME, "Monsters", "ReadAtUse"), // a partner's attack kind (task 6.5)
        (system_inventory::NAME, "CompanionRules", "ReadAtUse"), // the partner gear lists (task 6.5)
        (system_inventory::NAME, "WorldSettings", "ReadAtUse"), // the full potions (council P7A N8)
        (system_specialists::NAME, "ItemStats", "Reconcile"),
        (system_specialists::NAME, "ItemAttributes", "Reconcile"),
        (system_specialists::NAME, "SpecialistRules", "Reconcile"),
        (system_companions::NAME, "Monsters", "Reconcile"),
        (system_companions::NAME, "CompanionRules", "Reconcile"),
        (system_companions::NAME, "ItemStats", "Reconcile"),
        (system_companions::NAME, "Shells", "Reconcile"),
        (system_companions::NAME, "Runes", "Reconcile"),
        (system_companions::NAME, "MapGrid", "ReadAtUse"),
        (system_companions::NAME, "Texts", "ReadAtUse"),
        (system_companions::NAME, "ItemAttributes", "ReadAtUse"), // a partner card's look (task 6.5)
        (system_companions::NAME, "Skills", "ReadAtUse"),         // card and pet skills (task 6.5)
        (system_stats::NAME, "SpecialistRules", "Reconcile"),
        (system_rewards::NAME, "ItemAttributes", "ReadAtUse"), // a group's drop line names the item (task 8.4)
        (system_rewards::NAME, "Texts", "ReadAtUse"),          // the item's name text (task 8.4)
        (system_inventory::NAME, "SocialRules", "ReadAtUse"),  // a grouped owner's time on the ground (task 8.4)
        (system_inventory::NAME, "BazaarRules", "ReadAtUse"),  // the medal items' `u_i` (Batch C, task 8.8 Q6)
        (system_groups::NAME, "SocialRules", "ReadAtUse"),
        (system_groups::NAME, "Monsters", "ReadAtUse"), // a team member's name in the party list
        (system_groups::NAME, "Texts", "ReadAtUse"),
        (system_trade::NAME, "ItemAttributes", "ReadAtUse"), // `cannot_trade`, the pocket and stack received (task 8.7)
        (system_trade::NAME, "WorldSettings", "ReadAtUse"),  // `max_gold`, the net gold of a side
        (system_trade::NAME, "MapAttributes", "ReadAtUse"),  // base maps only
        (system_bazaar::NAME, "BazaarRules", "ReadAtUse"),   // limits, fees, pages, medals (task 8.8)
        (system_bazaar::NAME, "ItemStats", "ReadAtUse"),     // what may be listed, its search keys
        (system_bazaar::NAME, "ItemAttributes", "ReadAtUse"),
        (system_bazaar::NAME, "MapAttributes", "ReadAtUse"), // c_skill on a general map only
        (system_bazaar::NAME, "Texts", "ReadAtUse"),         // item names in its lines
    ]
    .into_iter()
    .map(|(reader, part, policy)| (reader, part.to_owned(), policy.to_owned()))
    .collect();
    expected.sort_unstable();
    assert_eq!(declared, expected);
}
