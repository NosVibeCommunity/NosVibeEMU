//! The session registry: one session per account, keys that expire, and one winner per key.

use ids::{AccountId, ChannelId, CharacterId};
use lobby::{
    ChannelMove, ChannelMoveError, ClaimError, ExitCompletion, HoldError, IssueError, LinkId, LoginMethod, Session,
    SessionBounds, SessionState, Sessions, SignedIn, Ticket, WorldEntry, WorldExit, WorldGate, WorldLink, WorldRefused,
};
use persistence::LoginName;
use proto::Region;
use proto::channel::SessionKey;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::time::Instant;

const CHANNEL: ChannelId = ChannelId::new(1);
const OTHER: ChannelId = ChannelId::new(2);
const CHARACTER: CharacterId = CharacterId::new(5);
const LINK: LinkId = LinkId::new(11);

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
    assert!(sessions.is_online(AccountId::new(1), now));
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
    assert!(!sessions.is_online(AccountId::new(2), now));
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
    assert!(sessions.is_online(AccountId::new(3), later));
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
    assert!(sessions.is_online(AccountId::new(1), now));
    sessions.release(AccountId::new(1), ticket);
    assert!(!sessions.is_online(AccountId::new(1), now));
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
    fn enter(&self, _: WorldEntry) -> Result<WorldLink, WorldRefused> {
        Err(WorldRefused)
    }

    fn leave(&self, exit: WorldExit, _: ExitCompletion) {
        self.exits.lock().unwrap().push(exit);
        panic!("the test world panics on exit");
    }
}

/// The connection's task unwinds from a panic of its own (in the character screen, say) while its character is in the
/// world, and the world's exit panics too: the process must not abort, the world hears the exit once, and the session
/// ends: the completion the panic dropped completes it (`docs/spec/connection/sessions.md` §3).
#[test]
fn a_world_that_panics_on_exit_while_the_connection_unwinds_ends_the_session() {
    let sessions = Arc::new(Sessions::new());
    let now = Instant::now();
    let account = AccountId::new(1);
    let ticket = sessions.issue(signed_in(1, now), key(7), now).unwrap();
    let claimed = sessions.claim(ticket, CHANNEL, 10, false, now).unwrap();
    let world = PanicsOnExit::default();
    let unwound = catch_unwind(AssertUnwindSafe(|| {
        let mut guard = sessions.hold(&claimed, &world).unwrap();
        assert!(sessions.enter_world(account, ticket, CHARACTER));
        guard.entered_world(CHARACTER, LINK);
        panic!("the character screen panics");
    }));
    assert!(unwound.is_err());
    assert_eq!(
        *world.exits.lock().unwrap(),
        [WorldExit {
            account,
            character: CHARACTER,
            channel: CHANNEL,
            link: LINK,
        }]
    );
    assert!(sessions.get(account).is_none());
    assert_eq!(sessions.on_channel(CHANNEL), 0);
    // The account signs in again.
    assert!(sessions.issue(signed_in(1, now), key(8), now).is_ok());
}

/// A world that keeps every exit with its completion, for the test to complete.
#[derive(Default)]
struct Exits {
    exits: Mutex<Vec<(WorldExit, ExitCompletion)>>,
}

impl Exits {
    /// The completion of the only exit so far.
    fn take(&self) -> (WorldExit, ExitCompletion) {
        let mut exits = self.exits.lock().unwrap();
        assert_eq!(exits.len(), 1, "one exit");
        exits.pop().unwrap()
    }
}

impl WorldGate for Exits {
    fn enter(&self, _: WorldEntry) -> Result<WorldLink, WorldRefused> {
        Err(WorldRefused)
    }

    fn leave(&self, exit: WorldExit, done: ExitCompletion) {
        self.exits.lock().unwrap().push((exit, done));
    }
}

const BOUNDS: SessionBounds = SessionBounds {
    leave: Duration::from_secs(30),
    move_ticket: Duration::from_secs(240),
};

/// Account 1 with key 7, in the world on `CHANNEL` with `CHARACTER`, held by a guard on `world`; the guard is dropped
/// (the connection ends) by `end`.
fn in_world(sessions: &Arc<Sessions>, now: Instant) -> (Ticket, Session) {
    let ticket = sessions.issue(signed_in(1, now), key(7), now).unwrap();
    let claimed = sessions.claim(ticket, CHANNEL, 10, false, now).unwrap();
    assert!(sessions.enter_world(AccountId::new(1), ticket, CHARACTER));
    (ticket, claimed)
}

/// The channel move account 1 is on.
fn granted_move(sessions: &Sessions) -> ChannelMove {
    sessions.get(AccountId::new(1)).unwrap().channel_move().unwrap()
}

/// Holds `claimed` in the world on `world`, then ends the connection.
fn end_connection(sessions: &Arc<Sessions>, claimed: &Session, world: &Exits) {
    let mut guard = sessions.hold(claimed, world).unwrap();
    guard.entered_world(CHARACTER, LINK);
}

#[test]
fn a_session_in_the_world_stays_leaving_until_the_world_completes_its_exit() {
    let sessions = Arc::new(Sessions::with_bounds(BOUNDS));
    let now = Instant::now();
    let account = AccountId::new(1);
    let (_, claimed) = in_world(&sessions, now);
    let world = Exits::default();
    end_connection(&sessions, &claimed, &world);

    let (exit, done) = world.take();
    assert_eq!(
        (exit.account, exit.character, exit.channel, exit.link),
        (account, CHARACTER, CHANNEL, LINK)
    );
    assert!(matches!(
        sessions.get(account).map(|s| s.state),
        Some(SessionState::Leaving {
            character: CHARACTER,
            moving_to: None,
            ..
        })
    ));
    // Off the channel at once, but still holding the account: a login is refused meanwhile.
    assert_eq!(sessions.on_channel(CHANNEL), 0);
    assert!(sessions.is_online(account, now));
    assert_eq!(
        sessions.issue(signed_in(1, now), key(8), now),
        Err(IssueError::AlreadyConnected)
    );

    done.complete();
    assert!(sessions.get(account).is_none());
    assert!(!sessions.is_online(account, now));
    sessions.issue(signed_in(1, now), key(8), now).unwrap();
}

#[test]
fn the_wait_for_the_world_is_bounded() {
    let sessions = Arc::new(Sessions::with_bounds(BOUNDS));
    let now = Instant::now();
    let account = AccountId::new(1);
    let (ticket, claimed) = in_world(&sessions, now);
    let world = Exits::default();
    end_connection(&sessions, &claimed, &world);
    let (_, done) = world.take();

    // The leaving started at the guard's drop, a moment after `now`: just before the bound it still holds.
    let before = now + BOUNDS.leave - Duration::from_millis(1);
    assert!(sessions.is_online(account, before));
    let after = Instant::now() + BOUNDS.leave;
    assert!(!sessions.is_online(account, after));
    // A login after the bound takes the account (the lapsed session is forgotten, with an error in the log), and the
    // late completion leaves the new session alone.
    let new = sessions.issue(signed_in(1, after), key(8), after).unwrap();
    assert_ne!(new, ticket);
    done.complete();
    assert_eq!(sessions.get(account).map(|s| s.ticket), Some(new));
}

#[test]
fn a_completion_dropped_by_the_world_ends_the_leaving_too() {
    let sessions = Arc::new(Sessions::with_bounds(BOUNDS));
    let now = Instant::now();
    let (_, claimed) = in_world(&sessions, now);
    let world = Exits::default();
    end_connection(&sessions, &claimed, &world);
    drop(world.take());
    assert!(sessions.get(AccountId::new(1)).is_none());
}

/// Council round 2 of Phase 2: a completion the world dropped (a panic in `leave` before the final save) completed
/// the exit as durable, so a granted move became a ticket and the target channel loaded what the save never stored
/// (D22). A dropped completion, or one completed as unsaved, ends the session and cancels the move.
#[test]
fn an_exit_not_saved_cancels_the_channel_move() {
    for dropped in [true, false] {
        let sessions = Arc::new(Sessions::with_bounds(BOUNDS));
        let account = AccountId::new(1);
        let (ticket, claimed) = in_world(&sessions, Instant::now());
        sessions.handle(account, ticket).grant_channel_move(OTHER).unwrap();
        let granted = granted_move(&sessions);
        let world = Exits::default();
        end_connection(&sessions, &claimed, &world);
        let (_, done) = world.take();
        if dropped {
            drop(done);
        } else {
            done.complete_unsaved();
        }
        let now = Instant::now();
        assert!(sessions.get(account).is_none(), "dropped: {dropped}");
        assert!(sessions.moving(key(7), now).is_none());
        assert_eq!(sessions.claim_move(granted, OTHER, now), Err(ClaimError::NoSession));
        assert!(!sessions.is_online(account, now));
        sessions.issue(signed_in(1, now), key(8), now).unwrap();
    }
}

/// Council round 2 of Phase 2: a handle was bound to the account and the ticket only, and the ticket survives a
/// channel move, so a late call through the handle of the entry on the first channel granted a move to the entry on
/// the second. A handle is bound to the entry it was made for.
#[test]
fn a_handle_of_an_earlier_entry_grants_nothing() {
    let sessions = Arc::new(Sessions::with_bounds(BOUNDS));
    let account = AccountId::new(1);
    let (ticket, claimed) = in_world(&sessions, Instant::now());
    let first = sessions.handle(account, ticket);
    first.grant_channel_move(OTHER).unwrap();
    let granted = granted_move(&sessions);
    let world = Exits::default();
    end_connection(&sessions, &claimed, &world);
    world.take().1.complete();
    let (moved, _) = sessions.claim_move(granted, OTHER, Instant::now()).unwrap();
    assert!(sessions.enter_world(account, ticket, CHARACTER));
    assert_eq!(moved.ticket, ticket);

    // The entry on the first channel is over: its handle grants nothing, the handle of the entry here does.
    assert_eq!(first.grant_channel_move(CHANNEL), Err(ChannelMoveError::NotInWorld));
    assert!(matches!(
        sessions.get(account).map(|s| s.state),
        Some(SessionState::InWorld { moving_to: None, .. })
    ));
    sessions.handle(account, ticket).grant_channel_move(CHANNEL).unwrap();
}

#[test]
fn a_login_waits_for_the_leaving_session_and_no_longer() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap();
    runtime.block_on(async {
        let bounds = SessionBounds {
            leave: Duration::from_millis(300),
            ..BOUNDS
        };
        let sessions = Arc::new(Sessions::with_bounds(bounds));
        let account = AccountId::new(1);
        let (_, claimed) = in_world(&sessions, Instant::now());
        let world = Exits::default();
        end_connection(&sessions, &claimed, &world);
        let (_, done) = world.take();

        // A deadline before the world answers: not settled.
        let soon = Instant::now() + Duration::from_millis(20);
        assert!(!sessions.settled(account, soon).await);
        assert!(Instant::now() >= soon);

        // The world completes while the login waits: settled at once.
        let started = Instant::now();
        let completer = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(30));
            done.complete();
        });
        assert!(sessions.settled(account, started + Duration::from_secs(5)).await);
        assert!(started.elapsed() < bounds.leave);
        completer.join().unwrap();
        assert!(sessions.get(account).is_none());

        // The world never answers: settled when the bound lapses, not at the login's deadline.
        let (_, claimed) = in_world(&sessions, Instant::now());
        end_connection(&sessions, &claimed, &world);
        let _kept = world.take();
        let started = Instant::now();
        assert!(sessions.settled(account, started + Duration::from_secs(5)).await);
        assert!(started.elapsed() < Duration::from_secs(5));
        assert!(!sessions.is_online(account, Instant::now()));

        // No session, or one not leaving: settled at once.
        assert!(sessions.settled(AccountId::new(9), Instant::now()).await);
    });
}

#[test]
fn a_granted_move_waits_on_the_target_channel_for_one_handshake() {
    let sessions = Arc::new(Sessions::with_bounds(BOUNDS));
    let now = Instant::now();
    let account = AccountId::new(1);
    let (ticket, claimed) = in_world(&sessions, now);
    let handle = sessions.handle(account, ticket);
    assert_eq!(handle.grant_channel_move(CHANNEL), Err(ChannelMoveError::SameChannel));
    handle.grant_channel_move(OTHER).unwrap();
    let granted = granted_move(&sessions);
    assert_eq!(granted.ticket(), ticket);
    assert_eq!(handle.grant_channel_move(OTHER), Err(ChannelMoveError::AlreadyMoving));
    // Still on its channel until the connection ends.
    assert_eq!(sessions.on_channel(CHANNEL), 1);

    let world = Exits::default();
    end_connection(&sessions, &claimed, &world);
    let (_, done) = world.take();
    assert_eq!(handle.grant_channel_move(OTHER), Err(ChannelMoveError::NotInWorld));
    // Found by its key while leaving, but not taken before the world's final save.
    assert_eq!(sessions.moving(key(7), now).map(|s| s.ticket), Some(ticket));
    assert!(sessions.pending(key(7), now).is_none());
    assert_eq!(sessions.claim_move(granted, OTHER, now), Err(ClaimError::NoSession));

    done.complete();
    let moving = sessions.get(account).unwrap().state;
    assert!(
        matches!(
            moving,
            SessionState::Moving {
                to: OTHER,
                character: CHARACTER,
                ..
            }
        ),
        "{moving:?}"
    );
    // The account is still held: a login is refused, the normal handshake does not find the key.
    assert!(sessions.is_online(account, now));
    assert_eq!(
        sessions.issue(signed_in(1, now), key(8), now),
        Err(IssueError::AlreadyConnected)
    );
    assert!(sessions.pending(key(7), now).is_none());
    assert_eq!(
        sessions.claim(ticket, OTHER, 10, false, now),
        Err(ClaimError::NoSession)
    );

    // Only the target channel takes it, once, whatever its load.
    assert_eq!(
        sessions.claim_move(granted, CHANNEL, now),
        Err(ClaimError::WrongChannel)
    );
    let (session, character) = sessions.claim_move(granted, OTHER, now).unwrap();
    assert_eq!(character, CHARACTER);
    assert_eq!(session.state, SessionState::ChoosingCharacter { channel: OTHER });
    assert_eq!(session.ticket, ticket);
    assert_eq!(sessions.on_channel(OTHER), 1);
    assert_eq!(sessions.claim_move(granted, OTHER, now), Err(ClaimError::NoSession));
    assert!(sessions.moving(key(7), now).is_none());
}

#[test]
fn a_move_not_taken_in_time_ends_the_session() {
    let sessions = Arc::new(Sessions::with_bounds(BOUNDS));
    let now = Instant::now();
    let account = AccountId::new(1);
    let (ticket, claimed) = in_world(&sessions, now);
    sessions.handle(account, ticket).grant_channel_move(OTHER).unwrap();
    let granted = granted_move(&sessions);
    let world = Exits::default();
    end_connection(&sessions, &claimed, &world);
    world.take().1.complete();

    let expired = Instant::now() + BOUNDS.move_ticket;
    assert!(sessions.moving(key(7), expired).is_none());
    assert_eq!(sessions.claim_move(granted, OTHER, expired), Err(ClaimError::NoSession));
    assert!(!sessions.is_online(account, expired));
    // The next login takes the account, and the key is free again.
    sessions.issue(signed_in(2, expired), key(7), expired).unwrap();
    sessions.issue(signed_in(1, expired), key(8), expired).unwrap();
}

#[test]
fn a_session_not_in_the_world_ends_with_its_connection() {
    // The guard of a session that never entered the world releases it at once: no exit, no leaving.
    let sessions = Arc::new(Sessions::with_bounds(BOUNDS));
    let now = Instant::now();
    let ticket = sessions.issue(signed_in(1, now), key(7), now).unwrap();
    let claimed = sessions.claim(ticket, CHANNEL, 10, false, now).unwrap();
    let world = Exits::default();
    drop(sessions.hold(&claimed, &world).unwrap());
    assert!(world.exits.lock().unwrap().is_empty());
    assert!(sessions.get(AccountId::new(1)).is_none());
    assert_eq!(sessions.on_channel(CHANNEL), 0);
    assert_eq!(
        sessions.handle(AccountId::new(1), ticket).grant_channel_move(OTHER),
        Err(ChannelMoveError::NotInWorld)
    );
}

/// A completion that comes after the leave bound lapsed, with no login in between, finds the session gone: it must
/// not revive it (as `Moving` with a fresh ticket after a granted move, which would refuse logins for its lifetime and
/// let a stale `DAC` in), and waiters hear of it.
#[test]
fn a_late_completion_with_no_login_in_between_changes_nothing() {
    let bounds = SessionBounds {
        leave: Duration::from_millis(5),
        ..BOUNDS
    };
    for moving in [false, true] {
        let sessions = Arc::new(Sessions::with_bounds(bounds));
        let account = AccountId::new(1);
        let (ticket, claimed) = in_world(&sessions, Instant::now());
        let granted = moving.then(|| {
            sessions.handle(account, ticket).grant_channel_move(OTHER).unwrap();
            granted_move(&sessions)
        });
        let world = Exits::default();
        end_connection(&sessions, &claimed, &world);
        let (_, done) = world.take();
        std::thread::sleep(bounds.leave * 4);

        done.complete();
        let now = Instant::now();
        assert!(sessions.get(account).is_none(), "moving: {moving}");
        assert!(!sessions.is_online(account, now));
        assert!(sessions.moving(key(7), now).is_none());
        if let Some(granted) = granted {
            assert_eq!(sessions.claim_move(granted, OTHER, now), Err(ClaimError::NoSession));
        }
        sessions.issue(signed_in(1, now), key(8), now).unwrap();
    }
}

/// The client reconnects to the target channel as soon as it reads `mz`, possibly before the old connection's task has
/// ended (the session is still in the world with the move granted): the target finds the move by its key and waits
/// for it to become claimable, within its own deadline.
#[test]
fn a_target_channel_waits_for_a_move_whose_old_connection_has_not_ended() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap();
    runtime.block_on(async {
        let sessions = Arc::new(Sessions::with_bounds(BOUNDS));
        let account = AccountId::new(1);
        let (ticket, claimed) = in_world(&sessions, Instant::now());
        sessions.handle(account, ticket).grant_channel_move(OTHER).unwrap();
        let granted = sessions.moving(key(7), Instant::now()).unwrap().channel_move().unwrap();
        assert_eq!(granted.ticket(), ticket);

        // The old connection never ends: the wait gives up at its deadline.
        let soon = Instant::now() + Duration::from_millis(20);
        assert!(!sessions.move_settled(granted, soon).await);
        assert!(Instant::now() >= soon);

        // It ends, and the world completes, while the target waits: claimable then.
        let world = Arc::new(Exits::default());
        let ender = {
            let (sessions, world) = (Arc::clone(&sessions), Arc::clone(&world));
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(30));
                end_connection(&sessions, &claimed, &world);
                std::thread::sleep(Duration::from_millis(30));
                world.take().1.complete();
            })
        };
        let started = Instant::now();
        assert!(sessions.move_settled(granted, started + Duration::from_secs(5)).await);
        assert!(started.elapsed() < Duration::from_secs(5));
        ender.join().unwrap();
        let (_, character) = sessions.claim_move(granted, OTHER, Instant::now()).unwrap();
        assert_eq!(character, CHARACTER);

        // A session in the world without a move is not found as moving, and has no move to wait for.
        let now = Instant::now();
        let ticket = sessions.issue(signed_in(3, now), key(9), now).unwrap();
        sessions.claim(ticket, CHANNEL, 10, false, now).unwrap();
        assert!(sessions.enter_world(AccountId::new(3), ticket, CHARACTER));
        assert!(sessions.moving(key(9), now).is_none());
        assert_eq!(sessions.get(AccountId::new(3)).unwrap().channel_move(), None);
    });
}

/// Council round 3 of Phase 2: the target channel's wait and claim were bound to the login's issuance, which survives
/// every move. A reconnect stalled during move 1 (to `OTHER`) could, after a second connection completed that move and
/// the session moved back and was granted a new move to `OTHER`, claim the later move. They are bound to the move.
#[test]
fn a_handshake_claims_only_the_move_it_started_waiting_for() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap();
    runtime.block_on(async {
        let sessions = Arc::new(Sessions::with_bounds(BOUNDS));
        let account = AccountId::new(1);
        let (ticket, claimed) = in_world(&sessions, Instant::now());
        // Move 1, to `OTHER`: the stalled reconnect finds it and keeps what it found.
        sessions.handle(account, ticket).grant_channel_move(OTHER).unwrap();
        let stalled = sessions.moving(key(7), Instant::now()).unwrap().channel_move().unwrap();
        let world = Exits::default();
        end_connection(&sessions, &claimed, &world);
        world.take().1.complete();

        // A second connection takes move 1 and enters the world on `OTHER`; move 2 back to `CHANNEL`, taken too.
        let (on_other, _) = sessions.claim_move(stalled, OTHER, Instant::now()).unwrap();
        assert!(sessions.enter_world(account, ticket, CHARACTER));
        sessions.handle(account, ticket).grant_channel_move(CHANNEL).unwrap();
        let back = granted_move(&sessions);
        assert_ne!(back, stalled);
        end_connection(&sessions, &on_other, &world);
        world.take().1.complete();
        let (on_channel, _) = sessions.claim_move(back, CHANNEL, Instant::now()).unwrap();
        assert!(sessions.enter_world(account, ticket, CHARACTER));
        // Move 3, to `OTHER` again: in the world with it granted, then leaving, then waiting for the client.
        sessions.handle(account, ticket).grant_channel_move(OTHER).unwrap();

        // The stalled reconnect of move 1 does not wait for move 3, and does not take it.
        let started = Instant::now();
        assert!(sessions.move_settled(stalled, started + Duration::from_secs(5)).await);
        assert!(started.elapsed() < Duration::from_secs(1));
        end_connection(&sessions, &on_channel, &world);
        world.take().1.complete();
        assert_eq!(
            sessions.claim_move(stalled, OTHER, Instant::now()),
            Err(ClaimError::NoSession)
        );
        // The handshake of move 3 takes it.
        let current = sessions.moving(key(7), Instant::now()).unwrap().channel_move().unwrap();
        assert_eq!(current.ticket(), stalled.ticket());
        let (_, character) = sessions.claim_move(current, OTHER, Instant::now()).unwrap();
        assert_eq!(character, CHARACTER);
    });
}

/// Council G2: an account is held (for a fixture) only while it has no session; while held, no login gets one.
#[test]
fn an_account_is_held_only_without_a_session_and_keeps_logins_out() {
    let sessions = Arc::new(Sessions::new());
    let now = Instant::now();
    let account = AccountId::new(1);
    // Signed in (waiting for its handshake), then on the character screen: refused.
    let ticket = sessions.issue(signed_in(1, now), key(7), now).unwrap();
    assert_eq!(sessions.hold_account(account, now).err(), Some(HoldError::HasSession));
    sessions.claim(ticket, CHANNEL, 10, false, now).unwrap();
    assert_eq!(sessions.hold_account(account, now).err(), Some(HoldError::HasSession));
    sessions.release(account, ticket);

    let hold = sessions.hold_account(account, now).unwrap();
    assert_eq!(
        sessions.issue(signed_in(1, now), key(8), now),
        Err(IssueError::AlreadyConnected)
    );
    assert_eq!(sessions.hold_account(account, now).err(), Some(HoldError::Held));
    // Other accounts are not held.
    sessions.issue(signed_in(2, now), key(9), now).unwrap();
    drop(hold);
    sessions.issue(signed_in(1, now), key(8), now).unwrap();

    // A key that expired unused does not hold the account.
    let later = now + Duration::from_secs(241);
    drop(sessions.hold_account(account, later).unwrap());
}

/// Council R1-1: a ban ends every session of the account. A session on a channel enters the world no more and is
/// granted no move; one leaving has its move cancelled; a waiting key or move is forgotten.
#[test]
fn ending_an_account_ends_every_state_of_its_session() {
    let account = AccountId::new(1);
    let now = Instant::now();
    // Signed in: the key stops working.
    let sessions = Arc::new(Sessions::with_bounds(BOUNDS));
    let ticket = sessions.issue(signed_in(1, now), key(7), now).unwrap();
    assert!(sessions.end_account(account, now));
    assert!(sessions.pending(key(7), now).is_none());
    assert_eq!(
        sessions.claim(ticket, CHANNEL, 10, false, now),
        Err(ClaimError::NoSession)
    );

    // On the character screen: no entry into the world.
    let ticket = sessions.issue(signed_in(1, now), key(8), now).unwrap();
    sessions.claim(ticket, CHANNEL, 10, false, now).unwrap();
    assert!(sessions.end_account(account, now));
    assert!(!sessions.enter_world(account, ticket, CHARACTER));
    sessions.release(account, ticket);

    // In the world: no move granted; a move granted before is cancelled when it leaves.
    let sessions = Arc::new(Sessions::with_bounds(BOUNDS));
    let (ticket, claimed) = in_world(&sessions, now);
    sessions.handle(account, ticket).grant_channel_move(OTHER).unwrap();
    let granted = granted_move(&sessions);
    assert!(sessions.end_account(account, now));
    assert!(sessions.handle(account, ticket).grant_channel_move(OTHER).is_err());
    let world = Exits::default();
    end_connection(&sessions, &claimed, &world);
    let (_, done) = world.take();
    done.complete();
    assert!(sessions.get(account).is_none(), "no move waits");
    assert_eq!(
        sessions.claim_move(granted, OTHER, Instant::now()),
        Err(ClaimError::NoSession)
    );

    // Leaving with a move: the move is cancelled, nothing was online.
    let sessions = Arc::new(Sessions::with_bounds(BOUNDS));
    let (ticket, claimed) = in_world(&sessions, now);
    sessions.handle(account, ticket).grant_channel_move(OTHER).unwrap();
    let world = Exits::default();
    end_connection(&sessions, &claimed, &world);
    assert!(!sessions.end_account(account, Instant::now()));
    let (_, done) = world.take();
    done.complete();
    assert!(sessions.get(account).is_none());

    // Moving, waiting on the target channel: forgotten.
    let sessions = Arc::new(Sessions::with_bounds(BOUNDS));
    let (ticket, claimed) = in_world(&sessions, now);
    sessions.handle(account, ticket).grant_channel_move(OTHER).unwrap();
    let granted = granted_move(&sessions);
    let world = Exits::default();
    end_connection(&sessions, &claimed, &world);
    world.take().1.complete();
    assert!(sessions.moving(key(7), Instant::now()).is_some());
    assert!(sessions.end_account(account, Instant::now()));
    assert_eq!(
        sessions.claim_move(granted, OTHER, Instant::now()),
        Err(ClaimError::NoSession)
    );
    assert!(!sessions.end_account(account, Instant::now()), "nothing left");
}
