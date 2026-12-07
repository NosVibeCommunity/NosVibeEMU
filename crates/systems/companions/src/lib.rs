//! Companions: a player's pets and partners (task 6.4; `docs/spec/companions/entities.md`, D116, D117).
//!
//! - [`look`]: how a companion is shown: its `in 2`, its name, its gauges (`pst`), the party list (`pinit`), its
//!   window (`sc_p`, `sc_n`, `sc_p_stc`, `p_clear`).
//! - [`team`]: the team on the map: the team members stand next to their owner at each map join (the
//!   [`game_api::MapJoinSlot::Mates`] slot) and leave with it ([`game_api::Event::LeftMap`]); one left far behind is
//!   placed next to it again (the tick); joining and leaving the team (`n_run 4`).
//! - [`orders`]: the client drives its mates (D116, no server AI): `ptctl` moves them after the server's checks,
//!   `say_p` makes one speak.
//! - [`reconcile`]: a reload that changes a companion's monster redraws its mate; one that removes it sends the
//!   companion to the kennel (D67's rule).
//! - [`fight`] (task 6.6): `suctl` checked and handed to combat (`Event::MateAttacks`), a fallen team member's fate
//!   (a saver or the kennel), its revival and the regeneration on the map tick, its owner's buffs again when the owner
//!   revives, its experience and level up shown.
//! - [`commands`]: `mate.add`, `mate.remove`, `mate.level`.
//!
//! The records are on the owner ([`game_api::Player::companions`]), the only copy of what is saved; a mate names its
//! record. Nothing here is scheduled: the team's delays are times on the records' owner ([`game_api::TeamDelay`]).

pub mod cards;
pub mod commands;
pub mod fight;
pub mod look;
pub mod messages;
pub mod orders;
pub mod reconcile;
pub mod sheet;
pub mod skills;
pub mod team;

use game_api::{EventKind, MapJoinSlot, NpcRun, Registrar, WorldEntrySlot};
use packets::companions::DialogRun;

/// The system's name in the registry.
pub const NAME: &str = "companions";

content::declare_reads!(
    /// What the companions system reads (`docs/plan/phase-6.md`, the reload table): a mate shows its companion's
    /// monster and keeps a stat sheet from it, the companion tables and a partner's items and their lines (task 6.5,
    /// [`game_api::MateContent`]), so those are reconciled; the rest at use.
    pub struct Reads {
        Monsters: Reconcile,       // a mate's look, its record's definition, its sheet's base
        CompanionRules: Reconcile, // the sheet's formula tables; limits, distances at use
        ItemStats: Reconcile,      // a partner's worn items and card on its sheet
        Shells: Reconcile,         // a partner's item's shell lines
        Runes: Reconcile,          // a partner's item's rune lines
        ItemAttributes: ReadAtUse, // a partner card's look, a saver's name
        Skills: ReadAtUse,         // a partner card's skills, a pet's skill and monster skill (`suctl`)
        MapGrid: ReadAtUse,        // the cells mates stand on and are ordered to
        Texts: ReadAtUse,          // a companion's monster name in its windows, a saver's name
    }
);

/// Registers the companions system.
pub fn register(r: &mut Registrar<'_>) {
    r.reads::<Reads>();
    r.reconcile(
        content::reload::ContentPart::Monsters,
        reconcile::reconcile,
        Some(reconcile::check),
    );
    r.reconcile(
        content::reload::ContentPart::CompanionRules,
        reconcile::companion_rules,
        Some(reconcile::check_rules),
    );
    for part in [
        content::reload::ContentPart::ItemStats,
        content::reload::ContentPart::Shells,
        content::reload::ContentPart::Runes,
    ] {
        r.reconcile(part, reconcile::sheets, None);
    }

    r.world_entry(WorldEntrySlot::Companions, look::send_windows_on_entry);
    r.map_join(MapJoinSlot::Mates, team::join_with_owner);

    r.packet("ptctl", orders::move_mates);
    r.packet("say_p", orders::say);
    r.packet("suctl", fight::attack);
    r.packet("npinfo", look::window_request);
    r.packet("psl", cards::transform_request);
    r.packet("ps_op", cards::learn);
    r.packet("u_ps", cards::use_skill);
    r.packet("u_pet", skills::use_pet_skill);
    // `n_run` is the npcs system's; the mate window's kind 4 comes from no NPC's dialog (D134).
    r.npc_run(
        DialogRun::MATE,
        NpcRun {
            needs_npc: false,
            handler: team::dialog,
        },
    );

    r.on(EventKind::JoinedMap, team::show_to_others);
    r.on(EventKind::LeftMap, team::leave_with_owner);
    r.on(EventKind::VisibilityChanged, team::on_visibility_changed);
    r.on(EventKind::Died, fight::on_died);
    r.on(EventKind::Revived, fight::on_owner_revived);
    r.on(EventKind::CompanionProgressed, fight::on_progressed);
    r.on(EventKind::PartnerGearChanged, sheet::on_gear_changed);
    r.on(EventKind::BuffsChanged, sheet::on_buffs_changed);
    r.on(EventKind::ItemChanged, sheet::on_card_changed);
    r.on(EventKind::FamilyChanged, sheet::on_family_changed);

    r.tick(team::tick);
    r.tick(fight::tick);

    commands::register(r);
}
