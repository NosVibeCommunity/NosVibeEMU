//! Friends and the blacklist (task 8.3, D162; `docs/spec/social/friends.md`): the shard's side of the realm's
//! relations.
//!
//! The realm holds every relation and decides (`realm::friends`): the lists at each entry (`finit`, `blinit`, always,
//! empty too), the online status of friends on every channel (`finfo` and a chat line), invitations and their answers,
//! deleting a friend (both rows in one write), the blacklist (offline characters too), friend chat. The shard keeps
//! what is local: a pending invitation on the invited player's shard (`World`'s invitations, with its timeout), the
//! player's blacklist in its social cache (what the other systems check without asking the realm), and the packets.

pub mod commands;
pub mod messages;
pub mod requests;

use game_api::Registrar;
use game_api::realm::RealmAnswerKind;

/// The system's name in the registry.
pub const NAME: &str = "friends";

content::declare_reads!(
    /// What friends reads, every part at use: the limits of the lists, the invitation's timeout, the friend chat's
    /// length.
    pub struct Reads {
        SocialRules: ReadAtUse, // max_friends, max_blacklist, invite_timeout_ms, friend_max_chars
    }
);

/// Registers friends.
pub fn register(r: &mut Registrar<'_>) {
    r.reads::<Reads>();
    r.packet("fins", requests::invite_or_answer);
    r.packet("fdel", requests::delete);
    r.packet("blins", requests::block);
    r.packet("bldel", requests::unblock);
    r.packet("btk", requests::talk);
    r.realm_answer(RealmAnswerKind::Friends, requests::answered);
    r.command(commands::ADD);
    r.command(commands::BLOCK);
}
