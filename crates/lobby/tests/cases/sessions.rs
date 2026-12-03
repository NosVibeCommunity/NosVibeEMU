//! The session registry: one session per account, keys that expire, and one winner per key.

use ids::{AccountId, ChannelId, CharacterId};
use lobby::{
    ClaimError, IssueError, LoginMethod, SessionState, Sessions, SignedIn, WorldEntry, WorldExit, WorldGate,
    WorldRefused,
};
use persistence::LoginName;
use proto::Region;
use proto::channel::SessionKey;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Mutex;
use std::time::Duration;
use tokio::time::Instant;

const CHANNEL: ChannelId = ChannelId::new(1);

fn key(n: u32) -> SessionKey {
    SessionKey::new(n).unwrap()
}

fn signed_in(account: u64, now: Instant) -> SignedIn {
    SignedIn {
        account: AccountId::new(account),
        login: LoginName::new("player").unwrap(),
        method: LoginMethod::Password,
        region: Region::English,
        expires: now + Duration::from_secs(240),
    }
}

#[test]
fn a_key_is_claimed_once_then_the_session_is_on_the_channel() {
    let sessions = Sessions::new();
    let now = Instant::now();
    let ticket = sessions.issue(signed_in(1, now), key(7), now).unwrap();
    assert_eq!(ticket.key(), key(7));
    assert_eq!(sessions.pending(key(7), now).map(|s| s.ticket), Some(ticket));

    let session = sessions.claim(ticket, CHANNEL, 10, false, now).unwrap();
    assert_eq!(session.state, SessionState::ChoosingCharacter { channel: CHANNEL });
    assert_eq!(sessions.on_channel(CHANNEL), 1);
    assert!(sessions.is_on_channel(AccountId::new(1)));
    assert_eq!(
        sessions.claim(ticket, CHANNEL, 10, false, now),
        Err(ClaimError::NoSession)
    );
    assert!(sessions.pending(key(7), now).is_none());
}

#[test]
fn a_new_login_replaces_a_waiting_session_and_is_refused_on_a_channel() {
    let sessions = Sessions::new();
    let now = Instant::now();
    let old = sessions.issue(signed_in(1, now), key(7), now).unwrap();
    let new = sessions.issue(signed_in(1, now), key(8), now).unwrap();
    // The old key no longer works.
    assert!(sessions.pending(key(7), now).is_none());
    assert_eq!(sessions.claim(old, CHANNEL, 10, false, now), Err(ClaimError::NoSession));
    sessions.claim(new, CHANNEL, 10, false, now).unwrap();
    assert_eq!(
        sessions.issue(signed_in(1, now), key(9), now),
        Err(IssueError::AlreadyConnected)
    );
}

#[test]
fn a_replacement_never_gets_the_key_it_replaces() {
    // A handshake that read the old session could otherwise claim the new one with the same key.
    let sessions = Sessions::new();
    let now = Instant::now();
    let old = sessions.issue(signed_in(1, now), key(7), now).unwrap();
    assert_eq!(
        sessions.issue(signed_in(1, now), key(7), now),
        Err(IssueError::KeyInUse)
    );
    assert_eq!(sessions.pending(key(7), now).map(|s| s.ticket), Some(old));
}

#[test]
fn a_claim_takes_only_the_issuance_it_authenticated() {
    // A handshake reads the session of key 7 (account 1) and checks its password; meanwhile account 1 signs in again
    // (key 8), which frees key 7, and account 2 is issued key 7. The late claim must not take account 2's session.
    let sessions = Sessions::new();
    let now = Instant::now();
    let read = sessions.issue(signed_in(1, now), key(7), now).unwrap();
    let handshake = sessions.pending(key(7), now).unwrap();
    sessions.issue(signed_in(1, now), key(8), now).unwrap();
    let other = sessions.issue(signed_in(2, now), key(7), now).unwrap();
    assert_ne!(read, other);
    assert_eq!(
        sessions.claim(handshake.ticket, CHANNEL, 10, false, now),
        Err(ClaimError::NoSession)
    );
    assert_eq!(sessions.on_channel(CHANNEL), 0);
    assert!(!sessions.is_on_channel(AccountId::new(2)));
    // The same after an expiry instead of a replacement.
    let later = now + Duration::from_secs(240);
    let expired = sessions.pending(key(8), now).unwrap().ticket;
    let third = sessions.issue(signed_in(3, later), key(8), later).unwrap();
    assert_eq!(
        sessions.claim(expired, CHANNEL, 10, false, later),
        Err(ClaimError::NoSession)
    );
    // The new holder still claims.
    sessions.claim(third, CHANNEL, 10, false, later).unwrap();
    assert_eq!(sessions.on_channel(CHANNEL), 1);
    assert!(sessions.is_on_channel(AccountId::new(3)));
}

#[test]
fn a_key_of_another_account_is_not_handed_out_twice() {
    let sessions = Sessions::new();
    let now = Instant::now();
    sessions.issue(signed_in(1, now), key(7), now).unwrap();
    assert_eq!(
        sessions.issue(signed_in(2, now), key(7), now),
        Err(IssueError::KeyInUse)
    );
    sessions.issue(signed_in(2, now), key(8), now).unwrap();
}

#[test]
fn keys_expire() {
    let sessions = Sessions::new();
    let now = Instant::now();
    let ticket = sessions.issue(signed_in(1, now), key(7), now).unwrap();
    let later = now + Duration::from_secs(240);
    assert!(sessions.pending(key(7), later).is_none());
    assert_eq!(
        sessions.claim(ticket, CHANNEL, 10, false, later),
        Err(ClaimError::NoSession)
    );
    // An expired session is forgotten at the next login, so its key can be drawn again.
    sessions.issue(signed_in(2, later), key(7), later).unwrap();
    assert!(sessions.get(AccountId::new(1)).is_none());
}

#[test]
fn the_expiry_sweep_leaves_replaced_and_claimed_sessions_alone() {
    let sessions = Sessions::new();
    let now = Instant::now();
    // Account 1 signs in, goes back to the server list and signs in again 100 s later: its first issuance is still
    // in the sweep's queue when it expires, but no longer the account's session.
    sessions.issue(signed_in(1, now), key(1), now).unwrap();
    let again = now + Duration::from_secs(100);
    sessions.issue(signed_in(1, again), key(2), again).unwrap();
    // Account 3 signs in and enters a channel; its key's lifetime passes while it is choosing a character.
    let entered = sessions.issue(signed_in(3, now), key(3), now).unwrap();
    sessions.claim(entered, CHANNEL, 10, false, now).unwrap();
    // A login after the first issuances expired sweeps them.
    let later = now + Duration::from_secs(250);
    sessions.issue(signed_in(4, later), key(4), later).unwrap();
    assert_eq!(
        sessions.pending(key(2), later).map(|s| s.account),
        Some(AccountId::new(1))
    );
    assert!(sessions.get(AccountId::new(3)).is_some());
    assert_eq!(sessions.on_channel(CHANNEL), 1);
    // The key of the replaced issuance is free again.
    sessions.issue(signed_in(5, later), key(1), later).unwrap();
}

#[test]
fn an_expired_key_behind_a_live_one_in_the_sweep_is_free() {
    let sessions = Sessions::new();
    let now = Instant::now();
    // Two logins computed their expiry before taking the lock, and the later expiry took it first.
    let live = SignedIn {
        expires: now + Duration::from_secs(300),
        ..signed_in(1, now)
    };
    sessions.issue(live, key(1), now).unwrap();
    sessions.issue(signed_in(2, now), key(2), now).unwrap();
    let later = now + Duration::from_secs(250);
    assert!(sessions.pending(key(2), later).is_none());
    // The sweep stops at the live session, but the expired key is free for another account.
    sessions.issue(signed_in(3, later), key(2), later).unwrap();
    assert!(sessions.get(AccountId::new(2)).is_none());
    assert_eq!(
        sessions.pending(key(2), later).map(|s| s.account),
        Some(AccountId::new(3))
    );
    assert_eq!(
        sessions.pending(key(1), later).map(|s| s.account),
        Some(AccountId::new(1))
    );
}

#[test]
fn a_full_channel_takes_only_moderators() {
    let sessions = Sessions::new();
    let now = Instant::now();
    let first = sessions.issue(signed_in(1, now), key(1), now).unwrap();
    let second = sessions.issue(signed_in(2, now), key(2), now).unwrap();
    let third = sessions.issue(signed_in(3, now), key(3), now).unwrap();
    sessions.claim(first, CHANNEL, 1, false, now).unwrap();
    assert_eq!(
        sessions.claim(second, CHANNEL, 1, false, now),
        Err(ClaimError::ChannelFull)
    );
    // Still waiting: it can try another channel.
    assert!(sessions.pending(key(2), now).is_some());
    sessions.claim(third, CHANNEL, 1, true, now).unwrap();
    assert_eq!(sessions.on_channel(CHANNEL), 2);
}

#[test]
fn release_frees_the_account_and_the_channel_but_only_with_the_right_ticket() {
    let sessions = Sessions::new();
    let now = Instant::now();
    let replaced = sessions.issue(signed_in(1, now), key(8), now).unwrap();
    let ticket = sessions.issue(signed_in(1, now), key(7), now).unwrap();
    sessions.claim(ticket, CHANNEL, 10, false, now).unwrap();
    assert!(!sessions.enter_world(AccountId::new(1), replaced, CharacterId::new(5)));
    assert!(sessions.enter_world(AccountId::new(1), ticket, CharacterId::new(5)));
    assert!(!sessions.enter_world(AccountId::new(1), ticket, CharacterId::new(5)));
    sessions.release(AccountId::new(1), replaced);
    assert!(sessions.is_on_channel(AccountId::new(1)));
    sessions.release(AccountId::new(1), ticket);
    assert!(!sessions.is_on_channel(AccountId::new(1)));
    assert_eq!(sessions.on_channel(CHANNEL), 0);
    sessions.issue(signed_in(1, now), key(7), now).unwrap();
}

#[test]
fn two_logins_of_one_account_at_once_leave_one_session() {
    let sessions = std::sync::Arc::new(Sessions::new());
    let now = Instant::now();
    let threads: Vec<_> = (1..=8_u32)
        .map(|n| {
            let sessions = std::sync::Arc::clone(&sessions);
            std::thread::spawn(move || {
                // Refused once another login has claimed its session.
                sessions
                    .issue(signed_in(1, now), key(n), now)
                    .is_ok_and(|ticket| sessions.claim(ticket, CHANNEL, 10, false, now).is_ok())
            })
        })
        .map(|t| t.join().unwrap())
        .collect();
    // Each login replaced the one before unless that one had claimed already: exactly one claim wins (the last
    // login always gets a session, and a claimed session cannot be replaced)...
    assert_eq!(threads.iter().filter(|won| **won).count(), 1);
    // ...and the registry counts exactly the sessions on the channel.
    assert_eq!(sessions.on_channel(CHANNEL), threads.iter().filter(|won| **won).count());
}

/// A world whose exit panics, recording each exit first.
#[derive(Default)]
struct PanicsOnExit {
    exits: Mutex<Vec<WorldExit>>,
}

impl WorldGate for PanicsOnExit {
    fn enter(&self, _: WorldEntry) -> Result<(), WorldRefused> {
        Ok(())
    }

    fn leave(&self, exit: WorldExit) {
        self.exits.lock().unwrap().push(exit);
        panic!("the test world panics on exit");
    }
}

/// The connection's task unwinds from a panic of its own (in the character screen, say) while its character is in the
/// world, and the world's exit panics too: the process must not abort, the world hears the exit once, and the session
/// ends (`docs/spec/connection/sessions.md` §3).
#[test]
fn a_world_that_panics_on_exit_while_the_connection_unwinds_ends_the_session() {
    let sessions = Sessions::new();
    let now = Instant::now();
    let account = AccountId::new(1);
    let ticket = sessions.issue(signed_in(1, now), key(7), now).unwrap();
    let claimed = sessions.claim(ticket, CHANNEL, 10, false, now).unwrap();
    let world = PanicsOnExit::default();
    let character = CharacterId::new(5);
    let unwound = catch_unwind(AssertUnwindSafe(|| {
        let mut guard = sessions.hold(&claimed, &world).unwrap();
        assert!(sessions.enter_world(account, ticket, character));
        guard.entered_world(character);
        panic!("the character screen panics");
    }));
    assert!(unwound.is_err());
    assert_eq!(
        *world.exits.lock().unwrap(),
        [WorldExit {
            account,
            character,
            channel: CHANNEL,
        }]
    );
    assert!(sessions.get(account).is_none());
    assert_eq!(sessions.on_channel(CHANNEL), 0);
    // The account signs in again.
    assert!(sessions.issue(signed_in(1, now), key(8), now).is_ok());
}
