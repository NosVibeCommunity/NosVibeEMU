//! Launcher tokens, on both backends (`docs/spec/connection/login.md`, "Launcher login").

use crate::support::{both_backends, hasher};
use ids::AccountId;
use persistence::{
    AccountStatus, ClientPasswordDigest, LauncherCodeDigest, LoginName, NewAccount, NewLauncherToken, RepoError,
    Repositories, Role, Timestamp,
};
use std::time::Duration;

both_backends!(
    a_fresh_token_signs_in_before_its_expiry_only,
    an_accepted_token_signs_in_again_within_its_window,
    an_unknown_code_signs_nobody_in,
    a_token_needs_an_existing_account,
    issuing_removes_the_accounts_dead_tokens,
    a_code_is_issued_once,
);

const MINUTE: Duration = Duration::from_secs(60);

fn t0() -> Timestamp {
    Timestamp::from_unix_micros(1_764_720_000_000_001)
}

fn at(minutes: u64) -> Timestamp {
    t0().saturating_add(MINUTE * u32::try_from(minutes).unwrap())
}

async fn account(repos: &Repositories, name: &str) -> AccountId {
    let credential = hasher()
        .hash(&ClientPasswordDigest::from_password("password"))
        .await
        .unwrap();
    repos
        .accounts
        .create_account(NewAccount {
            login: LoginName::new(name).unwrap(),
            credential,
            role: Role::Player,
            status: AccountStatus::Active,
        })
        .await
        .unwrap()
        .id
}

/// A token for `code`, issued at minute `issued`, signing in for the first time until minute `expires`.
fn token(account: AccountId, code: &str, issued: u64, expires: u64) -> NewLauncherToken {
    NewLauncherToken {
        code: LauncherCodeDigest::of(code.as_bytes()),
        account,
        issued_at: at(issued),
        expires_at: at(expires),
    }
}

async fn redeem(repos: &Repositories, code: &str, now: u64, accept_until: u64) -> Option<AccountId> {
    repos
        .accounts
        .redeem_launcher_token(&LauncherCodeDigest::of(code.as_bytes()), at(now), at(accept_until))
        .await
        .unwrap()
}

async fn a_fresh_token_signs_in_before_its_expiry_only(repos: Repositories) {
    let owner = account(&repos, "owner").await;
    repos
        .accounts
        .issue_launcher_token(token(owner, "early", 0, 2))
        .await
        .unwrap();
    repos
        .accounts
        .issue_launcher_token(token(owner, "late", 0, 2))
        .await
        .unwrap();
    assert_eq!(redeem(&repos, "early", 1, 60).await, Some(owner));
    // The expiry is exclusive.
    assert_eq!(redeem(&repos, "late", 2, 60).await, None);
}

async fn an_accepted_token_signs_in_again_within_its_window(repos: Repositories) {
    let owner = account(&repos, "owner").await;
    repos
        .accounts
        .issue_launcher_token(token(owner, "code", 0, 2))
        .await
        .unwrap();
    assert_eq!(redeem(&repos, "code", 1, 10).await, Some(owner));
    // After the fresh expiry, inside the accepted window: signs in, and the window moves to minute 20.
    assert_eq!(redeem(&repos, "code", 9, 20).await, Some(owner));
    assert_eq!(redeem(&repos, "code", 15, 25).await, Some(owner));
    // The window (now minute 25) is exclusive at its end.
    assert_eq!(redeem(&repos, "code", 25, 30).await, None);
}

async fn an_unknown_code_signs_nobody_in(repos: Repositories) {
    let owner = account(&repos, "owner").await;
    repos
        .accounts
        .issue_launcher_token(token(owner, "code", 0, 2))
        .await
        .unwrap();
    assert_eq!(redeem(&repos, "Code", 1, 10).await, None);
    assert_eq!(redeem(&repos, "", 1, 10).await, None);
}

async fn a_token_needs_an_existing_account(repos: Repositories) {
    let refused = repos
        .accounts
        .issue_launcher_token(token(AccountId::new(77), "code", 0, 2))
        .await;
    assert!(matches!(refused, Err(RepoError::UnknownAccount)), "{refused:?}");
    assert_eq!(redeem(&repos, "code", 1, 10).await, None);
}

async fn issuing_removes_the_accounts_dead_tokens(repos: Repositories) {
    let owner = account(&repos, "owner").await;
    let other = account(&repos, "other").await;
    repos
        .accounts
        .issue_launcher_token(token(owner, "expired", 0, 2))
        .await
        .unwrap();
    repos
        .accounts
        .issue_launcher_token(token(owner, "accepted", 0, 2))
        .await
        .unwrap();
    repos
        .accounts
        .issue_launcher_token(token(other, "others", 0, 2))
        .await
        .unwrap();
    assert_eq!(redeem(&repos, "accepted", 1, 100).await, Some(owner));
    // At minute 50 "expired" is dead; "accepted" (until 100) and the other account's token stay.
    repos
        .accounts
        .issue_launcher_token(token(owner, "new", 50, 52))
        .await
        .unwrap();
    assert_eq!(redeem(&repos, "accepted", 60, 100).await, Some(owner));
    assert_eq!(redeem(&repos, "new", 51, 100).await, Some(owner));
    // "expired" is gone: asked at minute 1, before its expiry, it would still have signed in.
    assert_eq!(redeem(&repos, "expired", 1, 100).await, None);
    assert_eq!(redeem(&repos, "others", 1, 100).await, Some(other));
}

async fn a_code_is_issued_once(repos: Repositories) {
    // The digest is the table's primary key: a second token with the same code would make the redemption pick an
    // account at random.
    let owner = account(&repos, "owner").await;
    let other = account(&repos, "other").await;
    repos
        .accounts
        .issue_launcher_token(token(owner, "code", 0, 2))
        .await
        .unwrap();
    for (account, issued) in [(other, 0), (owner, 0), (owner, 10)] {
        let again = repos
            .accounts
            .issue_launcher_token(token(account, "code", issued, issued + 2))
            .await;
        assert!(matches!(again, Err(RepoError::LauncherCodeTaken)), "{again:?}");
    }
    assert_eq!(redeem(&repos, "code", 1, 60).await, Some(owner));
}
