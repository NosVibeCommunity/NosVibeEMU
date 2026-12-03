//! [`AccountRepository`] on PostgreSQL.

use super::Database;
use super::rows::{self, Violation, database, db_id, ts_column, ts_param};
use crate::account::{Account, AccountStatus, Ban, LoginName, NewAccount, NewBan, Role};
use crate::credential::PasswordHash;
use crate::error::{CreateAccountError, RepoError};
use crate::launcher::{LauncherCodeDigest, NewLauncherToken};
use crate::repository::{AccountRepository, RepoFuture};
use crate::time::Timestamp;
use ids::AccountId;
use sqlx::Row;
use sqlx::postgres::PgRow;

/// The columns [`account_from_row`] reads (a macro, because `concat!` takes only literals).
macro_rules! account_columns {
    () => {
        "id, login, credential, role, status"
    };
}

fn account_from_row(row: &PgRow) -> Result<Account, RepoError> {
    Ok(Account {
        id: AccountId::new(rows::value::<i64, u64>(row, "id", "accounts.id")?),
        login: rows::parsed(row, "login", "accounts.login", |s: &str| LoginName::new(s).ok())?,
        credential: rows::parsed(row, "credential", "accounts.credential", |s: &str| {
            PasswordHash::parse(s).ok()
        })?,
        role: rows::parsed(row, "role", "accounts.role", Role::from_code)?,
        status: rows::parsed(row, "status", "accounts.status", AccountStatus::from_code)?,
    })
}

/// The columns [`ban_from_row`] reads.
macro_rules! ban_columns {
    () => {
        concat!(
            "account_id, reason, issued_by, ",
            ts_column!("starts_at"),
            " AS starts_at, ",
            ts_column!("ends_at"),
            " AS ends_at"
        )
    };
}

fn ban_from_row(row: &PgRow) -> Result<Ban, RepoError> {
    Ok(Ban {
        account: AccountId::new(rows::value::<i64, u64>(row, "account_id", "account_bans.account_id")?),
        reason: row.try_get("reason").map_err(database("reading a row"))?,
        issued_by: row.try_get("issued_by").map_err(database("reading a row"))?,
        starts_at: rows::timestamp(row, "starts_at")?,
        ends_at: rows::optional_timestamp(row, "ends_at")?,
    })
}

impl AccountRepository for Database {
    fn create_account(&self, account: NewAccount) -> RepoFuture<'_, Account, CreateAccountError> {
        Box::pin(async move {
            const SQL: &str =
                "INSERT INTO accounts (login, credential, role, status) VALUES ($1, $2, $3, $4) RETURNING id";
            let inserted = sqlx::query(SQL)
                .bind(account.login.as_str())
                .bind(account.credential.as_str())
                .bind(account.role.code())
                .bind(account.status.code())
                .fetch_one(self.pool())
                .await;
            let row = match inserted {
                Ok(row) => row,
                Err(e) => {
                    return Err(match rows::violation(&e) {
                        Some(Violation::Unique("accounts_login_unique")) => CreateAccountError::LoginTaken,
                        _ => database("creating an account")(e).into(),
                    });
                }
            };
            Ok(Account {
                id: AccountId::new(rows::value::<i64, u64>(&row, "id", "accounts.id")?),
                login: account.login,
                credential: account.credential,
                role: account.role,
                status: account.status,
            })
        })
    }

    fn find_by_login<'a>(&'a self, login: &'a LoginName) -> RepoFuture<'a, Option<Account>> {
        Box::pin(async move {
            // The first condition reads the unique index on `lower(login COLLATE "C")`; the second keeps the exact
            // spelling (the reference server matches it exactly).
            const SQL: &str = concat!(
                "SELECT ",
                account_columns!(),
                " FROM accounts WHERE lower(login COLLATE \"C\") = lower($1 COLLATE \"C\") AND login = $1"
            );
            let row = sqlx::query(SQL)
                .bind(login.as_str())
                .fetch_optional(self.pool())
                .await
                .map_err(database("finding an account by login"))?;
            row.as_ref().map(account_from_row).transpose()
        })
    }

    fn find_by_id(&self, id: AccountId) -> RepoFuture<'_, Option<Account>> {
        Box::pin(async move {
            const SQL: &str = concat!("SELECT ", account_columns!(), " FROM accounts WHERE id = $1");
            let Some(id) = db_id(id.get()) else { return Ok(None) };
            let row = sqlx::query(SQL)
                .bind(id)
                .fetch_optional(self.pool())
                .await
                .map_err(database("finding an account by ID"))?;
            row.as_ref().map(account_from_row).transpose()
        })
    }

    fn add_ban(&self, ban: NewBan) -> RepoFuture<'_, ()> {
        Box::pin(async move {
            const SQL: &str = concat!(
                "INSERT INTO account_bans (account_id, reason, issued_by, starts_at, ends_at) VALUES ($1, $2, $3, ",
                ts_param!(4),
                ", ",
                ts_param!(5),
                ")"
            );
            let Some(account) = db_id(ban.account.get()) else {
                return Err(RepoError::UnknownAccount);
            };
            let result = sqlx::query(SQL)
                .bind(account)
                .bind(&ban.reason)
                .bind(&ban.issued_by)
                .bind(ban.starts_at.unix_micros())
                .bind(ban.ends_at.map(Timestamp::unix_micros))
                .execute(self.pool())
                .await;
            match result {
                Ok(_) => Ok(()),
                Err(e) if matches!(rows::violation(&e), Some(Violation::ForeignKey)) => Err(RepoError::UnknownAccount),
                Err(e) => Err(database("adding a ban")(e)),
            }
        })
    }

    fn active_ban(&self, account: AccountId, now: Timestamp) -> RepoFuture<'_, Option<Ban>> {
        Box::pin(async move {
            const SQL: &str = concat!(
                "SELECT ",
                ban_columns!(),
                " FROM account_bans WHERE account_id = $1 AND lifted_at IS NULL AND starts_at <= ",
                ts_param!(2),
                " AND (ends_at IS NULL OR ends_at > ",
                ts_param!(2),
                ") ORDER BY ends_at DESC NULLS FIRST, id DESC LIMIT 1"
            );
            let Some(account) = db_id(account.get()) else {
                return Ok(None);
            };
            let row = sqlx::query(SQL)
                .bind(account)
                .bind(now.unix_micros())
                .fetch_optional(self.pool())
                .await
                .map_err(database("reading the active ban"))?;
            row.as_ref().map(ban_from_row).transpose()
        })
    }

    fn lift_bans<'a>(&'a self, account: AccountId, reason: &'a str, now: Timestamp) -> RepoFuture<'a, u64> {
        Box::pin(async move {
            const SQL: &str = concat!(
                "UPDATE account_bans SET lifted_at = ",
                ts_param!(3),
                ", lift_reason = $2 WHERE account_id = $1 AND lifted_at IS NULL AND (ends_at IS NULL OR ends_at > ",
                ts_param!(3),
                ")"
            );
            let Some(account) = db_id(account.get()) else {
                return Ok(0);
            };
            let done = sqlx::query(SQL)
                .bind(account)
                .bind(reason)
                .bind(now.unix_micros())
                .execute(self.pool())
                .await
                .map_err(database("lifting bans"))?;
            Ok(done.rows_affected())
        })
    }

    fn issue_launcher_token(&self, token: NewLauncherToken) -> RepoFuture<'_, ()> {
        Box::pin(async move {
            // One statement: the account's dead tokens go, the new one comes.
            const SQL: &str = concat!(
                "WITH dead AS (DELETE FROM launcher_tokens WHERE account_id = $2 AND ",
                "((accepted_until IS NULL AND expires_at <= ",
                ts_param!(3),
                ") OR accepted_until <= ",
                ts_param!(3),
                ")) INSERT INTO launcher_tokens (code_sha256, account_id, issued_at, expires_at) VALUES ($1, $2, ",
                ts_param!(3),
                ", ",
                ts_param!(4),
                ")"
            );
            let Some(account) = db_id(token.account.get()) else {
                return Err(RepoError::UnknownAccount);
            };
            let result = sqlx::query(SQL)
                .bind(token.code.as_bytes().as_slice())
                .bind(account)
                .bind(token.issued_at.unix_micros())
                .bind(token.expires_at.unix_micros())
                .execute(self.pool())
                .await;
            match result {
                Ok(_) => Ok(()),
                Err(e) => Err(match rows::violation(&e) {
                    Some(Violation::ForeignKey) => RepoError::UnknownAccount,
                    // The whole statement fails, so the account's dead tokens stay, as in the memory backend.
                    Some(Violation::Unique("launcher_tokens_pkey")) => RepoError::LauncherCodeTaken,
                    _ => database("issuing a launcher token")(e),
                }),
            }
        })
    }

    fn redeem_launcher_token<'a>(
        &'a self,
        code: &'a LauncherCodeDigest,
        now: Timestamp,
        accept_until: Timestamp,
    ) -> RepoFuture<'a, Option<AccountId>> {
        Box::pin(async move {
            // One statement, so two sign-ins with one code see each other's acceptance.
            const SQL: &str = concat!(
                "UPDATE launcher_tokens SET accepted_until = ",
                ts_param!(3),
                " WHERE code_sha256 = $1 AND ((accepted_until IS NULL AND expires_at > ",
                ts_param!(2),
                ") OR accepted_until > ",
                ts_param!(2),
                ") RETURNING account_id"
            );
            let row = sqlx::query(SQL)
                .bind(code.as_bytes().as_slice())
                .bind(now.unix_micros())
                .bind(accept_until.unix_micros())
                .fetch_optional(self.pool())
                .await
                .map_err(database("redeeming a launcher token"))?;
            row.map(|row| rows::value::<i64, u64>(&row, "account_id", "launcher_tokens.account_id").map(AccountId::new))
                .transpose()
        })
    }
}
