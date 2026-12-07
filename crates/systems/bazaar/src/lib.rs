//! NosBazaar (task 8.8, D167; `docs/spec/bazaar/bazaar.md`): the shard's side of the realm's listings.
//!
//! The realm holds every listing and its search index, and decides every operation on one in arrival order
//! (`realm::bazaar`): two buyers on two channels, or a buy and a claim, never both win. This system keeps what is the
//! player's: the window ([`window`]: `n_run 60` at the NPC, `c_skill` with a medal, `c_close`), the NosMerchant Medal
//! ([`medal`]), the checks of each request against the content's rules (`bazaar.toml`), and, once the realm reserved
//! an operation, the player's side of it (the item and the gold), held and saved with the realm's rows in one
//! transaction (`Ctx::save_with`, D156): listing ([`list`]), buying ([`buy`]), claiming ([`claim`]), repricing
//! ([`modify`]); and the pages ([`search`]).

pub mod buy;
pub mod claim;
pub mod list;
pub mod medal;
pub mod messages;
pub mod modify;
pub mod place;
pub mod search;
pub mod window;

use content::MedalTier;
use game_api::realm::{BazaarAnswer, RealmAnswer, RealmAnswerKind, RealmOp};
use game_api::{Ctx, EventKind, Registrar};
use ids::ItemKind;

/// The system's name in the registry.
pub const NAME: &str = "bazaar";

/// The `n_run` kind of NosBazaar's NPC.
///
/// Source: reference servers, the NPC run types (`OPEN_NOSBAZAAR = 60`).
pub const RUN_KIND: u16 = 60;

/// The use effects of NosMerchant Medal items (`usage = { effect = … }`, or none: the inventory dispatches an item
/// `bazaar.toml` lists as a `[[medal]]` as its tier's): which medal it is, and its days, come from `[[medal]]`.
///
/// Source: reference servers, the medal item handlers (effects 1003 gold and 1004 silver).
pub const MEDAL_EFFECTS: [i32; 2] = [MedalTier::Gold.use_effect(), MedalTier::Silver.use_effect()];

content::declare_reads!(
    /// What the bazaar reads, every part at use.
    pub struct Reads {
        BazaarRules: ReadAtUse,    // limits, fees, durations, pages, throttles, medals, the category tree
        ItemStats: ReadAtUse,      // an item's kind (quest items, cards), its search keys
        ItemAttributes: ReadAtUse, // its pocket, its flags (cannot sell, cannot trade), its name
        MapAttributes: ReadAtUse,  // a base map (`c_skill`)
        Texts: ReadAtUse,          // an item's name in the lines
    }
);

/// Registers the bazaar.
pub fn register(r: &mut Registrar<'_>) {
    r.reads::<Reads>();
    r.npc_run(
        RUN_KIND,
        game_api::NpcRun {
            needs_npc: true,
            handler: window::open_at_npc,
        },
    );
    r.packet("c_skill", window::open_with_medal);
    r.packet("c_close", window::close);
    r.packet("c_blist", search::search);
    r.packet("c_slist", search::mine);
    r.packet("c_reg", list::register);
    r.packet("c_buy", buy::buy);
    r.packet("c_scalc", claim::claim);
    r.packet("c_mod", modify::modify);
    for effect in MEDAL_EFFECTS {
        r.item_use(ItemKind::Special, effect, medal::use_medal);
    }
    r.on(EventKind::EnteredWorld, medal::login_notice);
    r.command(medal::command());
    for kind in [
        RealmAnswerKind::Bazaar,
        RealmAnswerKind::BazaarList,
        RealmAnswerKind::BazaarBuy,
        RealmAnswerKind::BazaarClaim,
        RealmAnswerKind::BazaarModify,
    ] {
        r.realm_answer(kind, answered);
    }
}

/// The realm's answers: the pages, the price change's question, a sale's notice; a reservation, reserved or
/// refused, goes to its operation's module.
fn answered(ctx: &mut Ctx<'_>, answer: &RealmAnswer) {
    match answer {
        RealmAnswer::Bazaar(BazaarAnswer::Search {
            character,
            page,
            now,
            listings,
        }) => search::found(ctx, *character, *page, *now, listings),
        RealmAnswer::Bazaar(BazaarAnswer::Mine {
            character,
            page,
            now,
            listings,
        }) => search::listed(ctx, *character, *page, *now, listings),
        RealmAnswer::Bazaar(BazaarAnswer::Quote {
            character,
            price,
            listing,
        }) => modify::quoted(ctx, *character, *price, listing.as_deref()),
        RealmAnswer::Bazaar(BazaarAnswer::Sold {
            seller, vnum, amount, ..
        }) => messages::sold(ctx, *seller, *vnum, *amount),
        RealmAnswer::Reserved {
            character,
            op_id,
            op: RealmOp::Bazaar(op),
        } => match op.kind {
            game_api::realm::BazaarOpKind::List => list::reserved(ctx, *character, *op_id, op),
            game_api::realm::BazaarOpKind::Buy => buy::reserved(ctx, *character, *op_id, op),
            game_api::realm::BazaarOpKind::Claim => claim::reserved(ctx, *character, *op_id, op),
            game_api::realm::BazaarOpKind::Modify => modify::reserved(ctx, *character, *op_id, op),
        },
        RealmAnswer::Refused { character, kind, why } => messages::refused(ctx, *character, *kind, *why),
        _ => {}
    }
}
