//! Races the registry and the storage must settle: one winner each.

use crate::support::{both, both_backends, info, server, texts};
use persistence::Repositories;
use testkit::client::{ClientError, LoginAnswer};

both_backends!(
    two_logins_of_one_account_at_once_enter_once,
    two_creations_of_one_name_at_once_create_one,
    two_handshakes_with_one_key_at_once_enter_once,
);

async fn two_logins_of_one_account_at_once_enter_once(repos: Repositories) {
    let server = server(repos).await;
    server.account("alice", "secret").await;
    let (first, second) = both(server.login("alice", "secret"), server.login("alice", "secret")).await;
    // Both get a server list (a new login replaces a waiting session, as in the reference server)...
    let (LoginAnswer::Granted(first), LoginAnswer::Granted(second)) = (first.unwrap(), second.unwrap()) else {
        panic!("both logins should get a server list");
    };
    // ...but only the later key enters a channel.
    let (a, b) = both(
        server.enter_with(&first, "alice", "secret", 1),
        server.enter_with(&second, "alice", "secret", 2),
    )
    .await;
    let entered = [&a, &b].iter().filter(|r| r.is_ok()).count();
    assert_eq!(entered, 1, "{a:?} {b:?}");
    for refused in [a, b].into_iter().filter_map(Result::err) {
        assert!(matches!(refused, ClientError::Closed), "{refused:?}");
    }
}

async fn two_creations_of_one_name_at_once_create_one(repos: Repositories) {
    let server = server(repos).await;
    server.account("alice", "secret").await;
    server.account("bob", "secret").await;
    let (mut alice, _) = server.enter("alice", "secret").await.unwrap();
    let (mut bob, _) = server.enter("bob", "secret").await.unwrap();
    let (a, b) = both(alice.send("Char_NEW Hero 0 0 0 0"), bob.send("Char_NEW hero 0 0 0 0")).await;
    a.unwrap();
    b.unwrap();
    let (a, b) = both(alice.recv(), bob.recv()).await;
    let answers = [a.unwrap(), b.unwrap()];
    let taken = info(&texts().name_taken);
    assert_eq!(answers.iter().filter(|line| **line == taken).count(), 1, "{answers:?}");
    assert_eq!(
        answers.iter().filter(|line| *line == "clist_start 0").count(),
        1,
        "{answers:?}"
    );
}

async fn two_handshakes_with_one_key_at_once_enter_once(repos: Repositories) {
    let server = server(repos).await;
    server.account("alice", "secret").await;
    let granted = server.login("alice", "secret").await.unwrap().granted().unwrap();
    let (a, b) = both(
        server.enter_with(&granted, "alice", "secret", 1),
        server.enter_with(&granted, "alice", "secret", 2),
    )
    .await;
    assert_eq!([&a, &b].iter().filter(|r| r.is_ok()).count(), 1, "{a:?} {b:?}");
}
