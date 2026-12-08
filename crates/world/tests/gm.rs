//! The game master overrides' side table (D175, `docs/plan/commands.md`): set and cleared per kind, kept across map
//! changes, dropped with the player, nothing on the player row.

use crate::support::{CHANNEL, player};
use content::CellPos;
use ids::MapId;
use proto::Codepage;
use world::{GameTime, GmOverride, GmOverrideKind, PlayerOverrides, World, WorldError};

#[test]
fn each_kind_is_set_and_cleared_on_its_own() {
    let mut world = World::new();
    let key = world.insert_player(player(1, Codepage::Windows1252)).unwrap();
    assert_eq!(world.gm_overrides().of(key), PlayerOverrides::default());
    assert_eq!(world.gm_override_bytes(key), Some(0), "no override, no entry");

    assert_eq!(world.set_gm_override(key, GmOverride::Speed(40)), Ok(None));
    assert_eq!(world.set_gm_override(key, GmOverride::Size(20)), Ok(None));
    assert_eq!(world.set_gm_override(key, GmOverride::GodMode), Ok(None));
    // A new value replaces the old one and says what it was.
    assert_eq!(
        world.set_gm_override(key, GmOverride::Speed(59)),
        Ok(Some(GmOverride::Speed(40)))
    );
    let gm = world.gm_overrides();
    assert_eq!(
        gm.of(key),
        PlayerOverrides {
            speed: Some(59),
            size: Some(20),
            zoom: None,
            god_mode: true,
        }
    );
    assert_eq!(
        (gm.speed(key), gm.size(key), gm.zoom(key), gm.god_mode(key)),
        (Some(59), Some(20), None, true)
    );
    assert_eq!(gm.get(key, GmOverrideKind::Zoom), None);
    assert_eq!(gm.get(key, GmOverrideKind::GodMode), Some(GmOverride::GodMode));
    assert!(world.gm_override_bytes(key).unwrap() > 0);

    // Clearing one kind leaves the others.
    assert_eq!(
        world.clear_gm_override(key, GmOverrideKind::Speed),
        Some(GmOverride::Speed(59))
    );
    assert_eq!(world.clear_gm_override(key, GmOverrideKind::Speed), None);
    assert_eq!(world.clear_gm_override(key, GmOverrideKind::Zoom), None);
    assert_eq!(world.gm_overrides().speed(key), None);
    assert_eq!(world.gm_overrides().size(key), Some(20));
    // The entry goes with its last override.
    world.clear_gm_override(key, GmOverrideKind::Size);
    world.clear_gm_override(key, GmOverrideKind::GodMode);
    assert!(world.gm_overrides().is_empty());
    assert_eq!(world.gm_override_bytes(key), Some(0));
}

#[test]
fn overrides_stay_across_maps_and_go_with_the_player() {
    let mut world = World::new();
    let key = world.insert_player(player(1, Codepage::Windows1252)).unwrap();
    let other = world.insert_player(player(2, Codepage::Windows1252)).unwrap();
    let (town, _) = world.open_base_instance(CHANNEL, MapId::new(1), GameTime::ZERO);
    let (field, _) = world.open_base_instance(CHANNEL, MapId::new(2), GameTime::ZERO);
    world.attach(key, town, CellPos::new(1, 1)).unwrap();
    world.set_gm_override(key, GmOverride::Zoom(3)).unwrap();
    world.set_gm_override(other, GmOverride::GodMode).unwrap();

    world.detach(key, GameTime::ZERO).unwrap();
    world.attach(key, field, CellPos::new(1, 1)).unwrap();
    assert_eq!(world.gm_overrides().zoom(key), Some(3), "a map change keeps them");

    let heap = world.heap_bytes();
    world.remove_player(key, GameTime::ZERO).unwrap();
    assert_eq!(world.gm_overrides().of(key), PlayerOverrides::default());
    assert_eq!(world.gm_overrides().len(), 1, "the other player's stay");
    assert!(world.heap_bytes() < heap);
    // A key of a player gone takes none.
    assert_eq!(
        world.set_gm_override(key, GmOverride::Speed(1)),
        Err(WorldError::NoPlayer(key))
    );
    assert_eq!(
        world.gm_overrides().iter().map(|(_, o)| o.god_mode).collect::<Vec<_>>(),
        [true]
    );
}
