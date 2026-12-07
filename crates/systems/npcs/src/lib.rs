//! NPCs: talking to them and the windows their dialogs open (task 7.3, `docs/spec/npcs/dialogs.md` and
//! `windows.md`; decisions D131–D134).
//!
//! - [`talk`]: `npc_req`: an NPC of the player's map within reach answers its dialog (`npc_req 2 <id> <dialog>`);
//!   `Event::NpcTalked` follows.
//! - [`run`]: `n_run`, owned here: the kind's registration ([`game_api::Registrar::npc_run`]) says whether it comes
//!   from an NPC's dialog; one that does runs only for an NPC within reach whose dialog has the button. Then the
//!   kind's handler runs, in its own system.
//! - [`windows`]: the kinds that open a window (`n_run 2`, `10`, `12`): the open window recorded on the player, then
//!   `wopen`; leaving the map closes it.
//! - [`commands`]: the `npc.inspect` command.
//!
//! The reach and the dialog an NPC shows are the engine's (`Ctx::npc_at_hand`, `Ctx::npc_dialog`), so the shops and
//! upgrades systems check their requests the same way.

pub mod commands;
pub mod run;
pub mod talk;
pub mod windows;

use game_api::{EventKind, NpcRun, Registrar};
use packets::npcs::run_kind;

/// The system's name in the registry.
pub const NAME: &str = "npcs";

content::declare_reads!(
    /// What the npcs system reads, every part at use: it keeps no state derived from content (D131: a dialog's
    /// buttons are checked at each request; a window open whose button a reload removed refuses the next request
    /// that needs it). The NPC's dialog and the reach are read through the engine (`Ctx::npc_dialog`).
    pub struct Reads {
        Spawns: ReadAtUse,  // `npc.inspect`: a placement
        Dialogs: ReadAtUse, // `npc.inspect`: its dialog's buttons
        Shops: ReadAtUse,   // `npc.inspect`: its shop
        Recipes: ReadAtUse, // `npc.inspect`: its recipes
    }
);

/// Registers the npcs system: `npc_req`, `n_run` and its window kinds, leaving the map, `npc.inspect`.
pub fn register(r: &mut Registrar<'_>) {
    r.reads::<Reads>();

    r.packet("npc_req", talk::request);
    r.packet("n_run", run::request);

    let window = |handler| NpcRun {
        needs_npc: true,
        handler,
    };
    r.npc_run(run_kind::UPGRADE, window(windows::upgrade));
    r.npc_run(run_kind::JEWELLERY, window(windows::jewellery));
    r.npc_run(run_kind::OPEN_WINDOW, window(windows::named));

    r.on(EventKind::LeftMap, windows::close_on_leaving);

    commands::register(r);
}
