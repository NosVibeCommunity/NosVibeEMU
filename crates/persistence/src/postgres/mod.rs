//! [`Database`]: the PostgreSQL backend.
//!
//! Queries are checked at run time, not at compile time (`docs/decisions/0003-runtime-queries.md`): every query of
//! this module runs in the shared test suite against a real database, which catches the same mistakes as `query!`
//! without its proc macro, offline data and database at build time.

mod accounts;
mod bazaar;
mod characters;
mod families;
mod gold;
mod items;
mod mail;
mod mates;
mod realm;
mod rows;

use crate::error::DatabaseError;
use crate::repository::Repositories;
use sqlx::SqlSafeStr;
use sqlx::migrate::{Migration, MigrationType, Migrator};
use sqlx::postgres::{PgConnectOptions, PgPool, PgPoolOptions};
use std::str::FromStr;
use std::time::Duration;

/// How to reach the database.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DatabaseConfig {
    /// A `postgres://` URL; `postgres:///<db>?host=/var/run/postgresql&port=5433` reaches a local server over its Unix
    /// socket with peer authentication.
    pub url: String,
    /// Connections in the pool at most.
    pub max_connections: u32,
    /// How long a query waits for a free connection before it fails.
    pub acquire_timeout: Duration,
}

impl DatabaseConfig {
    /// `url` with a pool of 8 connections and a 5-second wait for one.
    #[must_use]
    pub fn new(url: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            max_connections: 8,
            acquire_timeout: Duration::from_secs(5),
        }
    }

    pub(crate) fn connect_options(&self) -> Result<PgConnectOptions, DatabaseError> {
        PgConnectOptions::from_str(&self.url).map_err(|e| DatabaseError::new("reading the database URL", e))
    }
}

/// A pool of connections to one PostgreSQL database. Cheap to clone; clones share the pool.
#[derive(Debug, Clone)]
pub struct Database {
    pool: PgPool,
}

/// The migrations, embedded in the binary in order. A migration never changes once merged: the database stores its
/// checksum and refuses to start when an applied one differs. A change is a new file.
const MIGRATIONS: &[(i64, &str, &str)] = &[
    (1, "accounts", include_str!("../../migrations/0001_accounts.sql")),
    (2, "characters", include_str!("../../migrations/0002_characters.sql")),
    (
        3,
        "launcher_tokens",
        include_str!("../../migrations/0003_launcher_tokens.sql"),
    ),
    (4, "items", include_str!("../../migrations/0004_items.sql")),
    (5, "mates", include_str!("../../migrations/0005_mates.sql")),
    (6, "gold_events", include_str!("../../migrations/0006_gold_events.sql")),
    (
        7,
        "social_transfers",
        include_str!("../../migrations/0007_social_transfers.sql"),
    ),
    (8, "families", include_str!("../../migrations/0008_families.sql")),
    (9, "mail", include_str!("../../migrations/0009_mail.sql")),
    (10, "bazaar", include_str!("../../migrations/0010_bazaar.sql")),
];

impl Database {
    /// Opens a pool to the database of `config`. Connects once, so a wrong URL or a database that is down fails here.
    ///
    /// # Errors
    /// [`DatabaseError`] when the URL is invalid or the database cannot be reached.
    pub async fn connect(config: &DatabaseConfig) -> Result<Self, DatabaseError> {
        Self::connect_with(config, config.connect_options()?).await
    }

    pub(crate) async fn connect_with(
        config: &DatabaseConfig,
        options: PgConnectOptions,
    ) -> Result<Self, DatabaseError> {
        let pool = PgPoolOptions::new()
            .max_connections(config.max_connections)
            .acquire_timeout(config.acquire_timeout)
            .connect_with(options)
            .await
            .map_err(|e| DatabaseError::new("connecting to the database", e))?;
        Ok(Self { pool })
    }

    /// Applies every migration the database has not applied yet, in order, each in its own transaction. Safe to call
    /// from several processes at once (`sqlx` takes an advisory lock). The server calls it before it accepts players.
    ///
    /// # Errors
    /// [`DatabaseError`] when a migration fails, or an applied migration differs from the embedded one.
    pub async fn migrate(&self) -> Result<(), DatabaseError> {
        Self::migrator()
            .run(&self.pool)
            .await
            .map_err(|e| DatabaseError::new("applying the migrations", e))
    }

    /// The migration versions embedded in this binary, in order (a number may be missing while a parallel task's
    /// migration is not merged yet: 0009 landed before 0008).
    pub fn migration_versions() -> impl Iterator<Item = i64> {
        MIGRATIONS.iter().map(|(version, _, _)| *version)
    }

    /// The highest migration version embedded in this binary.
    #[must_use]
    pub fn latest_migration() -> i64 {
        MIGRATIONS.last().map_or(0, |(version, _, _)| *version)
    }

    fn migrator() -> Migrator {
        let migrations = MIGRATIONS
            .iter()
            .map(|(version, name, sql)| {
                Migration::new(
                    *version,
                    (*name).into(),
                    MigrationType::Simple,
                    sql.into_sql_str(),
                    false,
                )
            })
            .collect();
        Migrator::with_migrations(migrations)
    }

    /// Both repositories over this database.
    #[must_use]
    pub fn repositories(&self) -> Repositories {
        Repositories::of(self.clone())
    }

    /// Closes every connection; waits for the ones in use to come back. Later calls fail.
    pub async fn close(&self) {
        self.pool.close().await;
    }

    fn pool(&self) -> &PgPool {
        &self.pool
    }
}
