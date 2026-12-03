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
    sessions.issue(signed_in(1, now), key(7), now).unwrap();
    assert!(sessions.pending(key(7), now).is_some());

    let session = sessions.claim(key(7), CHANNEL, 10, false, now).unwrap();
    assert_eq!(session.state, SessionState::ChoosingCharacter { channel: CHANNEL });
    assert_eq!(sessions.on_channel(CHANNEL), 1);
    assert!(sessions.is_on_channel(AccountId::new(1)));
    assert_eq!(
        sessions.claim(key(7), CHANNEL, 10, false, now),
        Err(ClaimError::NoSession)
    );
    assert!(sessions.pending(key(7), now).is_none());
}

#[test]
fn a_new_login_replaces_a_waiting_session_and_is_refused_on_a_channel() {
    let sessions = Sessions::new();
    let now = Instant::now();
    sessions.issue(signed_in(1, now), key(7), now).unwrap();
    sessions.issue(signed_in(1, now), key(8), now).unwrap();
    // The old key no longer works.
    assert!(sessions.pending(key(7), now).is_none());
    sessions.claim(key(8), CHANNEL, 10, false, now).unwrap();
    assert_eq!(
        sessions.issue(signed_in(1, now), key(9), now),
        Err(IssueError::AlreadyConnected)
    );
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
    sessions.issue(signed_in(1, now), key(7), now).unwrap();
    let later = now + Duration::from_secs(240);
    assert!(sessions.pending(key(7), later).is_none());
    assert_eq!(
        sessions.claim(key(7), CHANNEL, 10, false, later),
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
    sessions.issue(signed_in(1, now), key(1), now).unwrap();
    sessions.issue(signed_in(2, now), key(2), now).unwrap();
    sessions.issue(signed_in(3, now), key(3), now).unwrap();
    sessions.claim(key(1), CHANNEL, 1, false, now).unwrap();
    assert_eq!(
        sessions.claim(key(2), CHANNEL, 1, false, now),
        Err(ClaimError::ChannelFull)
    );
    // Still waiting: it can try another channel.
    assert!(sessions.pending(key(2), now).is_some());
    sessions.claim(key(3), CHANNEL, 1, true, now).unwrap();
    assert_eq!(sessions.on_channel(CHANNEL), 2);
}

#[test]
fn release_frees_the_account_and_the_channel_but_only_with_the_right_key() {
    let sessions = Sessions::new();
    let now = Instant::now();
    sessions.issue(signed_in(1, now), key(7), now).unwrap();
    sessions.claim(key(7), CHANNEL, 10, false, now).unwrap();
    assert!(sessions.enter_world(AccountId::new(1), key(7), CharacterId::new(5)));
    assert!(!sessions.enter_world(AccountId::new(1), key(7), CharacterId::new(5)));
    sessions.release(AccountId::new(1), key(8));
    assert!(sessions.is_on_channel(AccountId::new(1)));
    sessions.release(AccountId::new(1), key(7));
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
                sessions.issue(signed_in(1, now), key(n), now).is_ok()
                    && sessions.claim(key(n), CHANNEL, 10, false, now).is_ok()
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
