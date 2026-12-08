//! Character stats (task 4.7, `docs/spec/stats/api.md`; the sheet itself is `rules::stats`, `docs/spec/stats/sheet.md`).
//!
//! - [`window`]: each player's stat sheet (`game_api::CharacterStats` on its row) rebuilt when a source changes (a map
//!   join, a worn item put on, taken off or changed, a tattoo, a level, a learned or forgotten skill, a buff) and the character window sent from it: `stat`,
//!   `cond` and `sc` at every map join, and after a rebuild only the packets whose values changed. The player's speed
//!   is the sheet's.
//! - [`reconcile`]: the reconcilers of the reload table (`docs/spec/content/reload.md` §5): a changed item, skill,
//!   shell option, rune, cellon option, tattoo design, class constant or base speed rebuilds the sheets of the players
//!   it reaches; the checker compares every sheet with a fresh one.
//! - [`api`]: `stats.get` (the versioned JSON answer with every contribution, its source and its client text),
//!   `stats.show` (`$stats`: short chat lines) and `stats.schema` (every stat and bucket name with its group, unit and
//!   description).
//! - [`monster`]: `monster.inspect`, a monster's or NPC's data with its decoded effects.
//!
//! Live state is the sheet on the player's row (derived, never saved); every definition is read through the view at
//! use or at rebuild. **No allocation on the game path once warm**: a rebuild refills the sheet's own buffers and the
//! packets go through the context's text buffer; only the API renders (and allocates).

pub mod api;
pub mod json;
pub mod monster;
pub mod reconcile;
pub mod speed;
pub mod window;

use content::reload::ContentPart;
use game_api::{EventKind, MapJoinSlot, Registrar};

/// The system's name in the registry.
pub const NAME: &str = "stats";

content::declare_reads!(
    /// What the stats system reads (`docs/plan/phase-4.md`, the reload table): every part the sheet derives from is
    /// `Reconcile` (the sheet is state kept from them); the texts, cards and monsters only the API and
    /// `monster.inspect` read, at use.
    pub struct Reads {
        ItemStats: Reconcile,       // a worn item's numbers and effects
        Shells: Reconcile,          // what a shell line adds
        Runes: Reconcile,           // what a rune line adds at its tier
        Cellons: Reconcile,         // what a cellon line adds
        Skills: Reconcile,          // a tattoo's skill, a learned passive skill
        Tattoos: Reconcile,         // which skills are tattoos
        BaseStats: Reconcile,       // the class's base-stat constants
        BaseSpeed: Reconcile,       // the class's base speed (taken over from the engine, D70)
        SpecialistRules: Reconcile, // a transformed player's card: free points, cost and effect tables, bonuses (D110)
        Texts: ReadAtUse,           // the client texts of `stats.get` and `$stats`
        Cards: ReadAtUse,           // card names in those texts
        Monsters: ReadAtUse,        // `monster.inspect`
    }
);

/// Registers the stats system: what it reads and its reconcilers, the three map join slots of the character window,
/// its event subscribers and its commands.
pub fn register(r: &mut Registrar<'_>) {
    r.reads::<Reads>();
    for (part, reconciler) in reconcile::RECONCILERS {
        let check = (part == ContentPart::ItemStats).then_some(reconcile::check as game_api::Checker);
        r.reconcile(part, reconciler, check);
    }

    r.map_join(MapJoinSlot::Stats, window::send_vitals);
    r.map_join(MapJoinSlot::Condition, window::send_condition);
    r.map_join(MapJoinSlot::StatSheet, window::send_statistics);

    for kind in [
        EventKind::Equipped,
        EventKind::TakenOff,
        EventKind::ItemChanged,
        EventKind::TattooChanged,
        EventKind::LevelChanged,
        EventKind::ClassChanged,
        EventKind::SkillsChanged,
        EventKind::BuffsChanged,
        EventKind::Transformed,
        EventKind::TurnedBack,
        EventKind::FamilyChanged,
    ] {
        r.on(kind, window::on_source_changed);
    }

    api::register(r);
    monster::register(r);
    speed::register(r);
}
