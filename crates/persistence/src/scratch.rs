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
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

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

/// `url` without what may be a secret: its user info (`user:password@`) and every `password` parameter. Text that
/// is not a URL (no `://`) is not shown at all: `"the URL in NOSVIBE_TEST_DATABASE_URL"` stands for it.
#[must_use]
pub fn without_credentials(url: &str) -> String {
    let Some((scheme, rest)) = url.split_once("://") else {
        return format!("the URL in {ADMIN_URL_VAR}");
    };
    // The authority ends at the first `/`, `?` or `#`; its user info at its last `@`.
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, tail) = rest.split_at(authority_end);
    let host = authority.rsplit_once('@').map_or(authority, |(_, host)| host);
    let (path, query_and_fragment) = tail.split_at(tail.find('?').unwrap_or(tail.len()));
    let mut shown = format!("{scheme}://{host}{path}");
    if let Some(query_and_fragment) = query_and_fragment.strip_prefix('?') {
        let (query, fragment) = query_and_fragment
            .split_once('#')
            .map_or((query_and_fragment, None), |(query, fragment)| (query, Some(fragment)));
        let kept: Vec<&str> = query
            .split('&')
            .filter(|pair| {
                let key = pair.split_once('=').map_or(*pair, |(key, _)| key);
                !key.eq_ignore_ascii_case("password")
            })
            .collect();
        if !kept.is_empty() {
            shown.push('?');
            shown.push_str(&kept.join("&"));
        }
        if let Some(fragment) = fragment {
            shown.push('#');
            shown.push_str(fragment);
        }
    }
    shown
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
    /// [`DatabaseError`] when the administration database cannot be reached, the user may not create databases, or a
    /// migration fails.
    pub async fn create() -> Result<Self, DatabaseError> {
        Self::create_with("").await
    }

    /// As [`ScratchDatabase::create`], with `options` appended to `CREATE DATABASE` (for example a template and a
    /// locale, to check that the schema does not depend on the database's collation). `options` is SQL: pass only
    /// text the test itself writes.
    ///
    /// # Errors
    /// As [`ScratchDatabase::create`]; also when the server refuses the options (an unknown locale).
    pub async fn create_with(options: &'static str) -> Result<Self, DatabaseError> {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos());
        let name = format!(
            "{NAME_PREFIX}{}_{nanos}_{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        );
        let admin = DatabaseConfig::new(admin_url());
        let url = database_url(&admin.url, &name)?;
        let mut connection = admin_connection(&admin).await?;
        // The name is ours (a prefix, digits and underscores), so it needs no quoting beyond the double quotes.
        sqlx::raw_sql(AssertSqlSafe(format!("CREATE DATABASE \"{name}\" {options}")))
            .execute(&mut connection)
            .await
            .map_err(|e| DatabaseError::new("creating a scratch database", e))?;
        let _ = connection.close().await;
        let options = admin.connect_options()?.database(&name);
        let database = Database::connect_with(&admin, options).await?;
        let scratch = Self {
            admin,
            name,
            url,
            database,
        };
        scratch.database.migrate().await?;
        Ok(scratch)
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
        let mut connection = admin_connection(&self.admin).await?;
        sqlx::raw_sql(AssertSqlSafe(format!(
            "DROP DATABASE IF EXISTS \"{}\" WITH (FORCE)",
            self.name
        )))
        .execute(&mut connection)
        .await
        .map_err(|e| DatabaseError::new("dropping a scratch database", e))?;
        let _ = connection.close().await;
        Ok(())
    }
}

async fn admin_connection(admin: &DatabaseConfig) -> Result<PgConnection, DatabaseError> {
    PgConnection::connect_with(&admin.connect_options()?)
        .await
        .map_err(|e| DatabaseError::new("connecting to the administration database", e))
}
