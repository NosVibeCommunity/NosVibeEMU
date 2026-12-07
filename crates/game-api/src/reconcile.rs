//! Reconcilers: what a reader that keeps state derived from a part of the content does when a commit changes the part
//! (plan §7.2 step 5, `docs/spec/content/reload.md` §5, decisions D37 and D40).

use crate::ctx::Ctx;
use content::Diff;
use content::reload::ContentPart;
use world::MapInstanceId;

/// Repairs what a system keeps of one open map instance after a commit changed a part it declared `Reconcile`: it
/// runs once per open instance of a map the part's change touches (`Diff::maps`), at the commit or a step after it,
/// in the instance's fault scope. [`Ctx::view`] reads the new version, [`Ctx::previous_view`] the one before.
pub type Reconciler = for<'s> fn(&mut Ctx<'s>, &Diff, MapInstanceId);

/// Checks the state a reconciler keeps against the current version (`content.check`, the probe): each violation it
/// finds, as a sentence. Runs once per shard; reads the world and the content through the [`Ctx`].
pub type Checker = for<'s> fn(&Ctx<'s>, &mut Vec<String>);

/// A system's reconciler of a part, as registered ([`crate::Registrar::reconcile`]).
#[derive(Clone, Copy, Debug)]
pub struct ReconcilerEntry {
    /// The system.
    pub system: &'static str,
    /// The part it reconciles.
    pub part: ContentPart,
    /// The reconciler.
    pub reconcile: Reconciler,
    /// Its checker, if the state it keeps is the server's (`None` when it is the clients', which the probe checks
    /// through its client model).
    pub check: Option<Checker>,
}

content::declare_reads!(
    /// What the engine (`shard`) reads itself (`docs/plan/phase-3.md`, the policy table): grids and client maps
    /// (walkable checks, `at`; it keeps the players' cells: `Reconcile`), map attributes (whether a map is a base map;
    /// its link, which decides who the clients draw across it: `Reconcile`), the world settings (the start and safe
    /// places, the idle time, the save interval: `ReadAtUse`) and the base speeds (the speed a character enters the
    /// world with, until its first map join gives it its sheet's: `ReadAtUse`; the stats system reconciles speeds,
    /// D70).
    /// An NPC's placement and its dialog (`Ctx::npc_dialog`: every system that checks a request against an NPC's dialog
    /// reads it through the engine, so the choice is made in one place: D131) at use.
    /// The engine's reconcilers are the shard's own; `world` functions that take the content (`linked_instance`,
    /// `broadcast`) are called by the engine only and count as its reads.
    pub struct EngineReads {
        MapGrid: Reconcile,
        MapAttributes: Reconcile,
        WorldSettings: ReadAtUse,
        BaseSpeed: ReadAtUse,
        Spawns: ReadAtUse,    // an NPC's dialog (`Ctx::npc_dialog`, D131)
        Dialogs: ReadAtUse,   // what that dialog offers, checked at each request
        Shops: ReadAtUse,     // an NPC's shop sign, whose services open windows (`Ctx::npc_offers_run`)
        ItemStats: ReadAtUse, // a stored specialist card's destroyed mark, settled on entering (PR #19 B2)
    }
);
