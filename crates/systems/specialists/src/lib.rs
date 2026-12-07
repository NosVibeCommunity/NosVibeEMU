//! Specialist cards (task 6.2; `docs/spec/specialists/transformation.md`, `points.md`, `cards.md`).
//!
//! - [`transform`]: `sl`: the bar (`sl 0`, `delay`, the dancing `guri`), transforming (`sl 1`) after the refusals in
//!   the reference server's order, turning back (`sl 0` again, both pools empty, the card no longer worn, a reload),
//!   the cooldown after it (`sd`); [`game_api::Event::Transformed`] and [`game_api::Event::TurnedBack`], which
//!   presence (the look), the stats system (the sheet), combat (the skill list) and the buffs system follow. Spending
//!   points (`sl 10`) is answered through [`transform::spend_points`], which task 6.3 fills.
//! - [`points`]: the character's point pool: `sp` at world entry and on every change, the drain while transformed
//!   and fighting, the daily refill (the shard's day, `Inbound::DayChanged`).
//! - [`tick`]: the map tick: the cooldown's end, the drain, the refill of the day.
//! - [`reconcile`]: a reload that changes the worn card's definition turns the player back or redraws its look; one
//!   that changes `specialists.toml` ends and lands the buffs a transformed card keeps running (D139).
//! - [`commands`]: `sp.set` and `sp.points`.
//!
//! **Timers are data.** The bar's start and the cooldown's end are times on the player's [`game_api::Fight`], the
//! drain's next tick on its [`game_api::Transformation`]: the map tick reads them, nothing is scheduled, so nothing
//! has to be cancelled on death, logout, a map change or a reload, and a recording keeps them.
//!
//! **No allocation once warm** but the transformation's box: a transform and a turn back write their packets through
//! the engine's buffers, the messages with a number are written on the stack (`transform_allocations`).

pub mod commands;
pub mod messages;
pub mod points;
pub mod reconcile;
pub mod tick;
pub mod timing;
pub mod transform;

use game_api::{EventKind, Registrar, WorldEntrySlot};

/// The system's name in the registry.
pub const NAME: &str = "specialists";

content::declare_reads!(
    /// What the specialists system reads (`docs/plan/phase-6.md`, the reload table): a transformation keeps its card's
    /// number and item morph, which [`reconcile`] repairs when the card's definition changes; the rest at use.
    pub struct Reads {
        ItemStats: Reconcile, // the worn card (kind, partner, points, element, reputation level), the fairy's element
        ItemAttributes: Reconcile, // the card's item `morph`
        // The bar, the cooldown, the pools' maxima, the drain at use; the buffs a transformed card keeps running (its
        // wings', its upgrade's, the blessing: D139) reconciled.
        SpecialistRules: Reconcile,
    }
);

/// Registers the specialists system: its reads, entry slot, packet, subscribers, tick and commands.
pub fn register(r: &mut Registrar<'_>) {
    r.reads::<Reads>();
    for (part, reconciler) in reconcile::RECONCILERS {
        r.reconcile(part, reconciler, Some(reconcile::check));
    }
    let (part, reconciler) = reconcile::KEPT_BUFFS;
    r.reconcile(part, reconciler, None);

    r.world_entry(WorldEntrySlot::SpecialistPoints, points::send_on_entry);

    r.packet("sl", transform::request);
    for effect in points::ITEM_EFFECTS {
        r.item_use(ids::ItemKind::Special, effect, points::use_item);
    }

    r.on(EventKind::Transformed, transform::on_transformed);
    r.on(EventKind::TurnedBack, transform::on_turned_back);
    r.on(EventKind::TakenOff, transform::on_card_changed);
    r.on(EventKind::Equipped, transform::on_card_changed);
    r.on(EventKind::LeavingWorld, transform::on_leaving);
    r.on(EventKind::LeftMap, transform::on_left_map);
    r.on(EventKind::TurnBackRequested, transform::on_turn_back_requested);
    r.on(EventKind::ItemChanged, transform::on_card_changed_progress);

    r.tick(tick::tick);

    commands::register(r);
}
