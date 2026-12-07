//! Families (task 8.5, D163, D164; `docs/spec/families/families.md`, `docs/spec/families/warehouse.md`): the shard's
//! side of the realm's families.
//!
//! The realm holds every family and decides every change of one (`realm::families`): founding, members, ranks and
//! rights, the notice, the quotes of the day, the history, experience and levels, the upgrades bought and the
//! warehouse's items. The shard checks what is its own before it asks (the founder's party, class, gold and place;
//! the item a member puts in; the room for an item taken out), sends the content's numbers with each request (the
//! realm reads no content), applies its side of a durable operation the realm reserved (the fee, an upgrade's price,
//! the item that leaves or arrives) and saves it with the operation's rows in one write (D156); it keeps what the
//! other systems read in the player's social cache (`world::social::FamilySummary`: the stat sheet's attack and
//! defence, the potions' bonus, the shop's upgrades, the map's tags), and draws the windows.
//!
//! - [`founding`]: Mimi's `n_run 23`, `glmk`, `glrm`.
//! - [`members`]: invitations, leaving, ranks and rights, the `%` commands, family chat, the windows' requests.
//! - [`stash`]: Salim's `n_run 1600..1605`, the warehouse's packets.
//! - [`answers`]: the realm's answers, drawn; [`reserved`]: the durable operations' shard side.
//! - [`summary`]: the cache's summary from the realm's card and the content.
//! - [`progress`]: level-ups and upgrades for the family's experience and history, entry and exit.
//! - [`commands`]: `family.xp` and `family.inspect`.

pub mod answers;
pub mod commands;
pub mod founding;
pub mod members;
pub mod messages;
pub mod progress;
pub mod reserved;
pub mod stash;
pub mod summary;

use game_api::realm::RealmAnswerKind;
use game_api::{EventKind, NpcRun, Registrar};

/// The system's name in the registry.
pub const NAME: &str = "families";

content::declare_reads!(
    /// What families reads, every part at use but the family rules and the items' attributes, reconciled into each
    /// member's summary (its bonuses and capacities, which the upgrade items' `family_upgrade` and the rules' values
    /// make: [`summary::reconcile`]; R1-8).
    pub struct Reads {
        FamilyRules: Reconcile,    // fees, limits, levels, the upgrades' values (the summaries reconciled)
        SocialRules: ReadAtUse,    // `[chat] family_max_chars`, `[group] invite_timeout_ms`
        ItemAttributes: Reconcile, // the upgrades' kinds and levels (the summaries reconciled); prices, pockets, stacks
        ItemStats: ReadAtUse,      // an item's kind (specialist cards and quest items stay out of the warehouse)
        Shops: ReadAtUse,          // Salim's upgrades (`n_run 1602..1605`)
    }
);

/// The `n_run` kinds of the families.
///
/// Source: reference servers, the NPC run types (`FAMILY_DIALOGUE` 23, `FAMILY_WAREHOUSE_OPEN` 1600,
/// `FAMILY_WAREHOUSE_HISTORY` 1601, the four upgrades 1602..1605; research 2 §1.1).
pub mod run_kind {
    /// Mimi Mentor's founding (`0`) and disbanding (`1`).
    pub const FAMILY: u16 = 23;
    /// Open the warehouse.
    pub const STASH_OPEN: u16 = 1600;
    /// The warehouse's history.
    pub const STASH_HISTORY: u16 = 1601;
    /// The warehouse's first level.
    pub const STASH_1: u16 = 1602;
    /// The warehouse's second level.
    pub const STASH_2: u16 = 1603;
    /// The members' first level.
    pub const MEMBERS_1: u16 = 1604;
    /// The members' second level.
    pub const MEMBERS_2: u16 = 1605;
}

/// The `guri` of the family faction eggs (`guri 750 <?> <?> <egg kind>`): a seam until the factions (Act 4).
pub const FACTION_GURI: u16 = 750;

/// Registers families.
pub fn register(r: &mut Registrar<'_>) {
    r.reads::<Reads>();
    let npc = |handler| NpcRun {
        needs_npc: true,
        handler,
    };
    r.npc_run(run_kind::FAMILY, npc(founding::mimi));
    r.npc_run(run_kind::STASH_OPEN, npc(stash::open));
    r.npc_run(run_kind::STASH_HISTORY, npc(stash::history_at_npc));
    for kind in [
        run_kind::STASH_1,
        run_kind::STASH_2,
        run_kind::MEMBERS_1,
        run_kind::MEMBERS_2,
    ] {
        r.npc_run(kind, npc(stash::upgrade));
    }
    r.packet("glmk", founding::create);
    r.packet("glrm", founding::disband);
    r.packet("gjoin", members::join);
    r.packet("gleave", members::leave);
    r.packet("glist", members::window);
    r.packet("fauth", members::rights);
    r.packet("fmg", members::manage);
    r.packet("fhis_cts", members::history);
    r.packet("today_cts", members::today_request);
    r.packet("frank_cts", members::ranking);
    r.packet(":", members::chat);
    r.packet("%", members::command);
    r.packet("f_deposit", stash::deposit);
    r.packet("f_withdraw", stash::withdraw);
    r.packet("f_repos", stash::reposition);
    r.packet("f_stash_end", stash::end);
    r.packet("fslog_cts", stash::history);
    r.guri(FACTION_GURI, members::faction_egg);
    r.realm_answer(RealmAnswerKind::Families, answers::answered);
    r.on(EventKind::EnteredWorld, progress::entered);
    r.on(EventKind::LeavingWorld, progress::leaving);
    r.on(EventKind::LevelChanged, progress::level_changed);
    r.on(EventKind::Upgraded, progress::upgraded);
    summary::register(r);
    commands::register(r);
}
