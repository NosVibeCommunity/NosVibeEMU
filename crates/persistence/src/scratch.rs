//! Throwaway databases for tests: each test gets its own, created, migrated and dropped again.
//!
//! The server never uses this module. It connects to an administration database with [`admin_url`]: by default
//! the local PostgreSQL 18 of the agent machine and the self-hosted runner (port 5433, Unix socket, peer
//! authentication as the current user, who needs `CREATEDB`), or whatever [`ADMIN_URL_VAR`] says (CI on Blacksmith
//! points it at its PostgreSQL service). So `cargo xtask check` runs the PostgreSQL tests with no setup.

use crate::error::DatabaseError;
use crate::postgres::{Database, DatabaseConfig};
use sqlx::postgres::PgConnection;
use sqlx::{AssertSqlSafe, ConnectOptions, Connection};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The environment variable that overrides [`DEFAULT_ADMIN_URL`].
pub const ADMIN_URL_VAR: &str = "NOSVIBE_TEST_DATABASE_URL";

/// The administration database used when [`ADMIN_URL_VAR`] is not set.
pub const DEFAULT_ADMIN_URL: &str = "postgres:///postgres?host=/var/run/postgresql&port=5433";

/// Prefix of every scratch database's name, so a leftover one (from a killed test run) is easy to recognise.
pub const NAME_PREFIX: &str = "nosvibe_scratch_";

/// The administration URL: [`ADMIN_URL_VAR`] if set and not empty, else [`DEFAULT_ADMIN_URL`].
#[must_use]
pub fn admin_url() -> String {
    std::env::var(ADMIN_URL_VAR)
        .ok()
        .filter(|url| !url.is_empty())
        .unwrap_or_else(|| DEFAULT_ADMIN_URL.to_owned())
}

/// The administration URL as it may be shown (a message, a log, a panic): [`admin_url`] without credentials
/// ([`without_credentials`]).
#[must_use]
pub fn shown_admin_url() -> String {
    without_credentials(&admin_url())
}

/// `url` without what may be a secret: its user info (`user:password@`) and every `password` parameter, whose name
/// is compared percent-decoded and case-insensitively (`pass%77ord` is one too, as PostgreSQL's URL reader decodes
/// it). Text that does not parse as a URL is not shown at all: `"the URL in NOSVIBE_TEST_DATABASE_URL"` stands for
/// it.
#[must_use]
pub fn without_credentials(url: &str) -> String {
    let hidden = || format!("the URL in {ADMIN_URL_VAR}");
    let Ok(mut parsed) = url::Url::parse(url) else {
        return hidden();
    };
    let has_user_info = !parsed.username().is_empty() || parsed.password().is_some();
    if has_user_info && (parsed.set_password(None).is_err() || parsed.set_username("").is_err()) {
        return hidden();
    }
    if let Some(query) = parsed.query() {
        let kept: Vec<&str> = query
            .split('&')
            .filter(|pair| {
                url::form_urlencoded::parse(pair.as_bytes())
                    .next()
                    .is_none_or(|(name, _)| !name.eq_ignore_ascii_case("password"))
            })
            .collect();
        let kept = kept.join("&");
        parsed.set_query((!kept.is_empty()).then_some(kept.as_str()));
    }
    parsed.into()
}

/// The URL of the database `name` on the server the administration URL `admin` reaches, for another process (a
/// scratch server) to connect with: built from `admin`'s options as parsed, with the database replaced. Nothing of
/// `admin` can name another database: a `dbname` parameter (which PostgreSQL's URL reader applies after the path) is
/// read into the options and replaced like the path.
///
/// # Errors
/// [`DatabaseError`] when `admin` is not a PostgreSQL URL.
pub fn database_url(admin: &str, name: &str) -> Result<String, DatabaseError> {
    let options = DatabaseConfig::new(admin).connect_options()?.database(name);
    // The options as a URL: host or socket, port, user, password, database, TLS, the statement cache. Two parameters
    // it leaves out are added back, so the child connects as the parent did.
    let mut url = options.to_url_lossy();
    {
        let mut query = url.query_pairs_mut();
        if let Some(application) = options.get_application_name() {
            query.append_pair("application_name", application);
        }
        if let Some(extra) = options.get_options() {
            query.append_pair("options", extra);
        }
    }
    Ok(url.to_string())
}

/// How long a connection to the administration database may take (connecting and signing in): a server that accepts
/// and never answers cannot hold a scratch database's creation or drop forever.
pub const ADMIN_CONNECT_WAIT: Duration = Duration::from_secs(10);

/// A scratch database before it exists: its name, chosen first, and whether its creation was sent. A creation cut
/// short (an error, or a caller that stops waiting for [`ScratchSlot::create`]) may still have made the database:
/// [`ScratchSlot::discard`] drops it then, by name.
#[derive(Debug)]
pub struct ScratchSlot {
    admin: DatabaseConfig,
    name: String,
    /// Set just before `CREATE DATABASE` is sent: from then on the database may exist.
    attempted: AtomicBool,
}

impl ScratchSlot {
    /// A fresh name (starting with [`NAME_PREFIX`]) next to the administration database ([`admin_url`]). Nothing is
    /// made yet.
    #[must_use]
    pub fn new() -> Self {
        Self::at(admin_url())
    }

    /// As [`ScratchSlot::new`], next to the administration database at `admin_url`.
    #[must_use]
    pub fn at(admin_url: impl Into<String>) -> Self {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos());
        let name = format!(
            "{NAME_PREFIX}{}_{nanos}_{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        );
        Self {
            admin: DatabaseConfig::new(admin_url),
            name,
            attempted: AtomicBool::new(false),
        }
    }

    /// The database's name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Whether its creation was sent: the database may exist.
    #[must_use]
    pub fn attempted(&self) -> bool {
        self.attempted.load(Ordering::SeqCst)
    }

    /// Creates the database, with `options` appended to `CREATE DATABASE`, and applies the migrations.
    ///
    /// # Errors
    /// As [`ScratchDatabase::create_with`]. The database may exist after an error: [`ScratchSlot::discard`].
    pub async fn create(&self, options: &'static str) -> Result<ScratchDatabase, DatabaseError> {
        let url = database_url(&self.admin.url, &self.name)?;
        let mut connection = admin_connection(&self.admin).await?;
        self.attempted.store(true, Ordering::SeqCst);
        // The name is ours (a prefix, digits and underscores), so it needs no quoting beyond the double quotes.
        sqlx::raw_sql(AssertSqlSafe(format!("CREATE DATABASE \"{}\" {options}", self.name)))
            .execute(&mut connection)
            .await
            .map_err(|e| DatabaseError::new("creating a scratch database", e))?;
        let _ = connection.close().await;
        let connect = self.admin.connect_options()?.database(&self.name);
        let database = Database::connect_with(&self.admin, connect).await?;
        let scratch = ScratchDatabase {
            admin: self.admin.clone(),
            name: self.name.clone(),
            url,
            database,
        };
        scratch.database.migrate().await?;
        Ok(scratch)
    }

    /// Drops the database if its creation was sent (ending any connection still open to it); nothing otherwise.
    ///
    /// # Errors
    /// [`DatabaseError`] when the administration database cannot be reached or the drop fails.
    pub async fn discard(&self) -> Result<(), DatabaseError> {
        if self.attempted() {
            drop_named(&self.admin, &self.name).await?;
        }
        Ok(())
    }
}

impl Default for ScratchSlot {
    fn default() -> Self {
        Self::new()
    }
}

/// A database of its own, migrated, dropped by [`ScratchDatabase::drop_database`].
///
/// Dropping the value without calling it leaves the database behind (its name starts with [`NAME_PREFIX`]); a test
/// runner should call it even when the test panics.
#[derive(Debug)]
pub struct ScratchDatabase {
    admin: DatabaseConfig,
    name: String,
    url: String,
    database: Database,
}

impl ScratchDatabase {
    /// Creates a new empty database next to the administration database and applies the migrations.
    ///
    /// # Errors
    /// [`DatabaseError`] when the administration database cannot be reached (within [`ADMIN_CONNECT_WAIT`]), the
    /// user may not create databases, or a migration fails.
    pub async fn create() -> Result<Self, DatabaseError> {
        Self::create_with("").await
    }

    /// As [`ScratchDatabase::create`], with `options` appended to `CREATE DATABASE` (for example a template and a
    /// locale, to check that the schema does not depend on the database's collation). `options` is SQL: pass only
    /// text the test itself writes. A creation that fails after the database was made drops it again (best effort).
    ///
    /// # Errors
    /// As [`ScratchDatabase::create`]; also when the server refuses the options (an unknown locale).
    pub async fn create_with(options: &'static str) -> Result<Self, DatabaseError> {
        let slot = ScratchSlot::new();
        let created = slot.create(options).await;
        if created.is_err() {
            let _ = slot.discard().await;
        }
        created
    }

    /// The database, migrated.
    #[must_use]
    pub fn database(&self) -> &Database {
        &self.database
    }

    /// Its name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Its URL, for a process of its own (a scratch server): [`database_url`] of the administration URL.
    #[must_use]
    pub fn url(&self) -> &str {
        &self.url
    }

    /// Closes the pool and drops the database, ending any connection still open to it.
    ///
    /// # Errors
    /// [`DatabaseError`] when the administration database cannot be reached or the drop fails.
    pub async fn drop_database(self) -> Result<(), DatabaseError> {
        self.database.close().await;
        drop_named(&self.admin, &self.name).await
    }
}

/// How long a drop is tried again while PostgreSQL refuses to end a process on the database ([`refused_to_end`]).
pub const DROP_RETRY_WAIT: Duration = Duration::from_secs(10);

/// The pause between two tries of a drop.
const DROP_RETRY_EVERY: Duration = Duration::from_millis(50);

/// Drops the scratch database `name` if it exists. `name` is one of [`ScratchSlot`]'s, so it needs no quoting beyond
/// the double quotes. A drop refused because a process on the database may not be ended ([`refused_to_end`]) is
/// tried again for [`DROP_RETRY_WAIT`].
async fn drop_named(admin: &DatabaseConfig, name: &str) -> Result<(), DatabaseError> {
    let mut connection = admin_connection(admin).await?;
    let sql = format!("DROP DATABASE IF EXISTS \"{name}\" WITH (FORCE)");
    let dropped = retry_while(DROP_RETRY_WAIT, DROP_RETRY_EVERY, refused_to_end, async || {
        sqlx::raw_sql(AssertSqlSafe(sql.as_str()))
            .execute(&mut connection)
            .await
            .map(drop)
    })
    .await;
    let _ = connection.close().await;
    dropped.map_err(|e| DatabaseError::new("dropping a scratch database", e))
}

/// Whether PostgreSQL refused a forced drop because it may not end a process on the database: SQLSTATE `42501`
/// ("permission denied to terminate process"). `WITH (FORCE)` ends the other connections only where the dropping
/// role may signal them, and the scratch databases' role is no superuser: an autovacuum worker, which runs as the
/// bootstrap superuser, visiting the new database at that moment refuses the drop. The worker is done within
/// moments (the database is small), so the drop is tried again.
#[must_use]
pub fn refused_to_end(error: &sqlx::Error) -> bool {
    error
        .as_database_error()
        .and_then(|error| error.code())
        .is_some_and(|code| code == "42501")
}

/// Runs `attempt` until it succeeds, fails with an error `again` does not take, or `wait` has passed since the first
/// try (then its last error), pausing `every` between two tries.
///
/// # Errors
/// The attempt's error.
pub async fn retry_while<E>(
    wait: Duration,
    every: Duration,
    again: impl Fn(&E) -> bool,
    mut attempt: impl AsyncFnMut() -> Result<(), E>,
) -> Result<(), E> {
    let deadline = tokio::time::Instant::now() + wait;
    loop {
        match attempt().await {
            Err(error) if again(&error) && tokio::time::Instant::now() + every <= deadline => {
                tokio::time::sleep(every).await;
            }
            done => return done,
        }
    }
}

/// A connection to the administration database, made within [`ADMIN_CONNECT_WAIT`].
async fn admin_connection(admin: &DatabaseConfig) -> Result<PgConnection, DatabaseError> {
    const CONTEXT: &str = "connecting to the administration database";
    let options = admin.connect_options()?;
    match tokio::time::timeout(ADMIN_CONNECT_WAIT, PgConnection::connect_with(&options)).await {
        Ok(connected) => connected.map_err(|e| DatabaseError::new(CONTEXT, e)),
        Err(elapsed) => Err(DatabaseError::new(CONTEXT, elapsed)),
    }
}
