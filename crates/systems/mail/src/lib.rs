//! Mail (task 8.6, D165; `docs/spec/mail/notes.md`, `docs/spec/mail/parcels.md`): the shard's side of the realm's
//! notes and parcels.
//!
//! - [`notes`]: `pst` (send, read, delete) to the realm, whose write-behind stores them; `post` lists, contents and
//!   deletions back, on any channel.
//! - [`parcels`]: `pcl` (claim, delete) reserved by the realm; the item stored whole with the receiver's save and the
//!   parcel's row in one transaction (`SaveWith`), its answer held until stored; `parcel` lists and outcomes.
//! - [`commands`]: `mail.parcel` (`$parcel`), a game master's parcel, made with the game master's save.
//! - [`messages`]: what the player is told.

pub mod commands;
pub mod messages;
pub mod notes;
pub mod parcels;

use game_api::realm::{MailAnswer, RealmAnswer, RealmAnswerKind};
use game_api::{Ctx, Registrar};

/// The system's name in the registry.
pub const NAME: &str = "mail";

content::declare_reads!(
    /// What mail reads, every part at use: the notes' limits, and the items' pockets and stacks.
    pub struct Reads {
        SocialRules: ReadAtUse,    // notes: lengths, cooldown, limits, blacklist
        ItemAttributes: ReadAtUse, // a parcel's pocket, a game master's parcel's stack
        ItemStats: ReadAtUse,      // a game master's parcel's item, its upgrade
        Texts: ReadAtUse,          // a game master's parcel's item name in the answer
    }
);

/// Registers mail.
pub fn register(r: &mut Registrar<'_>) {
    r.reads::<Reads>();
    r.packet("pst", notes::post);
    r.packet("pcl", parcels::parcel);
    r.realm_answer(RealmAnswerKind::Mail, answered);
    commands::register(r);
}

/// The realm's mail answers: notes, parcels, notices, and the parcels' reservations.
pub fn answered(ctx: &mut Ctx<'_>, answer: &RealmAnswer) {
    match answer {
        RealmAnswer::Mail(MailAnswer::Notice { to, notice }) => messages::notice(ctx, *to, notice),
        RealmAnswer::Mail(MailAnswer::Parcels { to, parcels, login }) => parcels::listed(ctx, *to, parcels, *login),
        RealmAnswer::Mail(answer) => notes::answered(ctx, answer),
        RealmAnswer::Reserved { .. } | RealmAnswer::Refused { .. } => parcels::reserved(ctx, answer),
        RealmAnswer::Deliver { .. }
        | RealmAnswer::Chat(_)
        | RealmAnswer::Friends(_)
        | RealmAnswer::Families(_)
        | RealmAnswer::Bazaar(_) => {}
    }
}
