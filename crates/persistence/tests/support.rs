//! Running a test case on a backend.

use persistence::scratch::ScratchDatabase;
use persistence::{CredentialHasher, HasherConfig, MemoryStore, Repositories};
use std::future::Future;

/// A runtime like the server's tokio runtime, on the test's thread.
pub fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("a tokio runtime")
}

/// A hasher with the cheapest parameters: the tests check behaviour, not the cost.
pub fn hasher() -> CredentialHasher {
    CredentialHasher::new(HasherConfig::INSECURE_FAST).expect("valid parameters")
}

/// Runs `case` against a new in-memory store.
pub fn on_memory<F, Fut>(case: F)
where
    F: FnOnce(Repositories) -> Fut,
    Fut: Future<Output = ()> + Send + 'static,
{
    runtime().block_on(case(MemoryStore::repositories()));
}

/// Runs `case` against a new scratch PostgreSQL database, and drops the database afterwards, also when the case
/// panics (the panic is then raised again).
pub fn on_postgres<F, Fut>(case: F)
where
    F: FnOnce(Repositories) -> Fut,
    Fut: Future<Output = ()> + Send + 'static,
{
    with_scratch(|scratch| case(scratch.database().repositories()));
}

/// The options of a scratch database whose collation is Turkish (ICU), where `lower('I')` is a dotless `ı`: the schema
/// must fold case the same as the memory backend there too.
pub const TURKISH: &str = "TEMPLATE template0 ENCODING 'UTF8' LOCALE_PROVIDER icu ICU_LOCALE 'tr-TR' LOCALE 'C.UTF-8'";

/// Runs `case` against a new scratch PostgreSQL database with a Turkish collation ([`TURKISH`]).
pub fn on_postgres_turkish<F, Fut>(case: F)
where
    F: FnOnce(Repositories) -> Fut,
    Fut: Future<Output = ()> + Send + 'static,
{
    with_scratch_options(TURKISH, |scratch| case(scratch.database().repositories()));
}

/// Runs `case` with a new scratch database and drops it afterwards, also when the case panics.
pub fn with_scratch<F, Fut>(case: F)
where
    F: FnOnce(&ScratchDatabase) -> Fut,
    Fut: Future<Output = ()> + Send + 'static,
{
    with_scratch_options("", case);
}

/// As [`with_scratch`], with options for `CREATE DATABASE`.
pub fn with_scratch_options<F, Fut>(options: &'static str, case: F)
where
    F: FnOnce(&ScratchDatabase) -> Fut,
    Fut: Future<Output = ()> + Send + 'static,
{
    runtime().block_on(async {
        let scratch = ScratchDatabase::create_with(options).await.unwrap_or_else(|e| {
            panic!(
                "no scratch database ({e}: {:?}); is PostgreSQL reachable at {}?",
                std::error::Error::source(&e),
                persistence::scratch::shown_admin_url()
            )
        });
        // A spawned task catches the case's panic, so the database is dropped before it propagates.
        let outcome = tokio::spawn(case(&scratch)).await;
        scratch.drop_database().await.expect("dropping the scratch database");
        if let Err(e) = outcome {
            std::panic::resume_unwind(e.into_panic());
        }
    });
}

/// Declares each case of a suite module twice: `memory::<case>` and `postgres::<case>`.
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
