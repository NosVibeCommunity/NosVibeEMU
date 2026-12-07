//! Groups (task 8.4, D161; `docs/spec/social/groups.md`): parties of up to three players of one channel.
//!
//! - [`invite`]: `pjoin` (invite 0/1, accept 3, decline 4; the return-point share 5/6/7 is a seam), the invitations
//!   with their deadline (`[group] invite_timeout_ms`).
//! - [`members`]: joining, leaving (`pleave`, leaving the world: never a map change), disbanding at one member, the
//!   leader's succession in join order; what each change sends at once (the party list `pinit`, the group tags
//!   `pidx`, the `info` and `msg` lines).
//! - [`bars`]: each member's bar of the others (`pst 1`), every second while the group lasts (one timer per group,
//!   none without groups).
//! - [`chat`]: group chat (`;text`, `spk 1 <id> 3`), muted players refused.
//! - [`sharing`]: the share mode (`gop 8`, the leader's), through [`game_api::Event::GroupSharingRequested`].
//! - [`commands`]: `group.list`, `group.sharing`.
//!
//! The groups and invitations live in the shard's social side tables ([`game_api::social`], D157); the drops and the
//! experience of a grouped kill are the rewards system's, which reads the same tables (`rewards::drops`), and the
//! party list's builder is shared with the companions ([`game_api::party`]): no system depends on another.

pub mod bars;
pub mod chat;
pub mod commands;
pub mod invite;
pub mod members;
pub mod sharing;
pub mod texts;

use game_api::{EventKind, Registrar};

/// The system's name in the registry.
pub const NAME: &str = "groups";

content::declare_reads!(
    /// What the groups read, every part at use: live state keeps players and numbers only.
    pub struct Reads {
        SocialRules: ReadAtUse, // the invitation's deadline, the most members, group chat's length
        Monsters: ReadAtUse,    // a team member's name in the party list (its monster's)
        Texts: ReadAtUse,       // the monster's name text
    }
);

/// Registers the groups system: its packets and its subscribers.
pub fn register(r: &mut Registrar<'_>) {
    r.reads::<Reads>();

    r.packet("pjoin", invite::pjoin);
    r.packet("pleave", members::pleave);
    r.packet(";", chat::group_chat);

    r.on(EventKind::JoinedMap, members::on_joined_map);
    r.on(EventKind::LeavingWorld, members::on_leaving_world);
    r.on(EventKind::GroupSharingRequested, sharing::on_sharing_requested);

    commands::register(r);
}
