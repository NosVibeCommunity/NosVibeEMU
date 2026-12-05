//! Running a case on a backend, and the helpers every case uses.

use lobby::{LobbyConfig, Texts};
use persistence::scratch::ScratchDatabase;
use persistence::{MemoryStore, Repositories};
use std::future::Future;
use std::time::Duration;
use testkit::client::ChannelClient;
use testkit::harness::{TestServer, test_config};

/// How long a test waits at most for the server to close a connection (or for a state it waits on). Only a failing
/// test waits this long, so it is generous: a loaded CI machine must not turn a slow close into a failure.
pub const CLOSE_WAIT: Duration = Duration::from_secs(30);

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .expect("a tokio runtime")
}

/// Runs `case` against a new in-memory store.
pub fn on_memory<F, Fut>(case: F)
where
    F: FnOnce(Repositories) -> Fut,
    Fut: Future<Output = ()> + Send + 'static,
{
    runtime().block_on(async {
        let outcome = tokio::spawn(case(MemoryStore::repositories())).await;
        if let Err(e) = outcome {
            std::panic::resume_unwind(e.into_panic());
        }
    });
}

/// Runs `case` against a new scratch PostgreSQL database, dropped afterwards also when the case panics.
pub fn on_postgres<F, Fut>(case: F)
where
    F: FnOnce(Repositories) -> Fut,
    Fut: Future<Output = ()> + Send + 'static,
{
    runtime().block_on(async {
        let scratch = ScratchDatabase::create().await.unwrap_or_else(|e| {
            panic!(
                "no scratch database ({e}); is PostgreSQL reachable at {}?",
                persistence::scratch::shown_admin_url()
            )
        });
        let outcome = tokio::spawn(case(scratch.database().repositories())).await;
        scratch.drop_database().await.expect("dropping the scratch database");
        if let Err(e) = outcome {
            std::panic::resume_unwind(e.into_panic());
        }
    });
}

/// Declares each case of a module twice: `memory::<case>` and `postgres::<case>`.
macro_rules! both_backends {
    ($($case:ident),* $(,)?) => {
        mod memory {
            $(
                #[test]
                fn $case() {
                    crate::support::on_memory(super::$case);
                }
            )*
        }

        mod postgres {
            $(
                #[test]
                fn $case() {
                    crate::support::on_postgres(super::$case);
                }
            )*
        }
    };
}

pub(crate) use both_backends;

/// A test server with the test configuration.
pub async fn server(repos: Repositories) -> TestServer {
    server_with(repos, |_| {}).await
}

/// A test server with the test configuration changed by `change`.
pub async fn server_with(repos: Repositories, change: impl FnOnce(&mut LobbyConfig)) -> TestServer {
    let mut config = test_config();
    // Most cases create several characters; the cooldown case sets its own.
    config.creation_cooldown = Duration::ZERO;
    change(&mut config);
    TestServer::start(config, repos).await.expect("binding loopback ports")
}

/// The default texts.
pub fn texts() -> Texts {
    Texts::default()
}

/// The `info` line of a text.
pub fn info(text: &str) -> String {
    format!("info {text}")
}

/// Checks that the server answered nothing to what was sent before: a deletion with a wrong password always answers
/// its dialog (the password is checked first), and the server answers a connection's packets in order.
pub async fn assert_no_answer(client: &mut ChannelClient) {
    client
        .send("Char_DEL 3 not-the-password")
        .await
        .expect("sending the probe");
    assert_eq!(
        client.recv().await.expect("the probe's answer"),
        info(&texts().wrong_password)
    );
}

/// A `clist` line of a new adventurer, nothing worn and no mates.
pub fn new_adventurer(slot: u8, name: &str, gender: u8, style: u8, color: u8) -> String {
    // Its starting set worn (D77): armour 12, weapon 1, secondary weapon 8; no hat, mask, fairy or costume.
    format!(
        "clist {slot} {name} 0 {gender} {style} {color} 0 0 1 0 -1.12.1.8.-1.-1.-1.-1 1 1 1 {} 0 0",
        ["-1"; 26].join(".")
    )
}

/// Runs two futures at once on this task and returns both outputs (tokio's `join!` needs its macros feature).
pub async fn both<A: Future, B: Future>(a: A, b: B) -> (A::Output, B::Output) {
    let (mut a, mut b) = (std::pin::pin!(a), std::pin::pin!(b));
    let (mut left, mut right) = (None, None);
    std::future::poll_fn(|cx| {
        if left.is_none()
            && let std::task::Poll::Ready(value) = a.as_mut().poll(cx)
        {
            left = Some(value);
        }
        if right.is_none()
            && let std::task::Poll::Ready(value) = b.as_mut().poll(cx)
        {
            right = Some(value);
        }
        match (left.take(), right.take()) {
            (Some(l), Some(r)) => std::task::Poll::Ready((l, r)),
            (l, r) => {
                (left, right) = (l, r);
                std::task::Poll::Pending
            }
        }
    })
    .await
}
