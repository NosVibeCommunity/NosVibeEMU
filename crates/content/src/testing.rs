//! Helpers for tests that build content in code ([`crate::ContentBuilder`]).

use crate::kinds::world::{
    BaseSpeedDoc, EconomyDoc, MapsDoc, PlaceDoc, PortalRulesDoc, SavesDoc, StartDoc, TaxDoc, WalkDoc, WorldDoc,
};

/// World settings with the reference server's values (`docs/spec/content/format.md`, "world"), and both the start
/// point (radius 0) and the safe place on `cell` of `map`.
#[must_use]
pub fn world_doc(map: u16, cell: (u16, u16)) -> WorldDoc {
    let (x, y) = cell;
    WorldDoc {
        start: StartDoc {
            map,
            x,
            y,
            radius: 0,
            items: Vec::new(),
            skills: crate::kinds::world::StartSkillsDoc::default(),
        },
        safe: PlaceDoc { map, x, y },
        base_speed: BaseSpeedDoc {
            adventurer: 14,
            swordsman: 14,
            archer: 15,
            mage: 13,
            martial_artist: 14,
        },
        walk: WalkDoc {
            base_distance: 5,
            distance_per_10_speed: 4,
            vehicle_margin: 3,
            cell_ms_at_speed_1: 2500,
        },
        portals: PortalRulesDoc {
            cooldown_ms: 2000,
            reach: 1,
        },
        maps: MapsDoc { idle_seconds: 300 },
        saves: SavesDoc { interval_seconds: 300 },
        respawn: Vec::new(),
        economy: economy_doc(),
        full_potion: Vec::new(),
        chat_links: Vec::new(),
    }
}

/// The economy settings with the reference server's values (`docs/spec/content/format.md`, "world").
#[must_use]
pub fn economy_doc() -> EconomyDoc {
    EconomyDoc {
        npc_reach: 5,
        max_gold: 1_000_000_000,
        sell_divisor: 20,
        durable_retry_ms: 10_000,
        tax: [(-200, 110), (-400, 120), (-600, 150), (-800, 150)]
            .into_iter()
            .map(|(dignity, percent)| TaxDoc { dignity, percent })
            .collect(),
    }
}
