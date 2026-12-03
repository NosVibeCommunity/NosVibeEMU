//! The session registry: one session per account, keys that expire, and one winner per key.

use ids::{AccountId, ChannelId, CharacterId};
use lobby::{ClaimError, IssueError, LoginMethod, SessionState, Sessions, SignedIn};
use persistence::LoginName;
use proto::Region;
use proto::channel::SessionKey;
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
