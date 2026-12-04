//! The tests of `game`: the registry of every system builds.

#[test]
fn the_registry_of_every_system_builds_and_declares_what_the_engine_reads() {
    let registry = game::registry().unwrap();
    assert_eq!(registry.systems().len(), game::SYSTEMS.len());
    for part in game_api::ENGINE_READS {
        assert!(
            registry.readers_of(part).any(|(reader, _)| reader == game_api::ENGINE),
            "{part:?}"
        );
    }
    // Every declaration uses its part's policy (`docs/plan/phase-2.md`, "Reload policies").
    for (reader, declaration) in registry.reads() {
        assert_eq!(
            declaration.policy,
            declaration.part.policy(),
            "{reader}: {:?}",
            declaration.part
        );
    }
}
