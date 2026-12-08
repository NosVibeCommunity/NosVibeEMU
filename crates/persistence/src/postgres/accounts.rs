//! [`AccountRepository`] on PostgreSQL.

use super::Database;
use super::rows::{self, Violation, database, db_id, ts_column, ts_param};
use crate::account::{Account, AccountStatus, BAN_HISTORY, Ban, BanRecord, LoginName, NewAccount, NewBan, Role};
use crate::credential::PasswordHash;
use crate::error::{CreateAccountError, RepoError};
use crate::launcher::{LauncherCodeDigest, NewLauncherToken};
use crate::repository::{AccountRepository, CharacterAccount, RepoFuture};
use crate::time::Timestamp;
use ids::{AccountId, CharacterId};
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
                .bind(rows::ts(ban.starts_at))
                .bind(ban.ends_at.map(rows::ts))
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
                .bind(rows::ts(now))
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
                .bind(rows::ts(now))
                .execute(self.pool())
                .await
                .map_err(database("lifting bans"))?;
            Ok(done.rows_affected())
        })
    }

    fn bans(&self, account: AccountId) -> RepoFuture<'_, Vec<BanRecord>> {
        Box::pin(async move {
            const SQL: &str = concat!(
                "SELECT ",
                ban_columns!(),
                ", ",
                ts_column!("lifted_at"),
                " AS lifted_at, lift_reason FROM account_bans WHERE account_id = $1 ORDER BY starts_at DESC, id DESC \
                 LIMIT $2"
            );
            let Some(account) = db_id(account.get()) else {
                return Ok(Vec::new());
            };
            let limit = i64::try_from(BAN_HISTORY).unwrap_or(i64::MAX);
            let rows = sqlx::query(SQL)
                .bind(account)
                .bind(limit)
                .fetch_all(self.pool())
                .await
                .map_err(database("reading the bans"))?;
            rows.iter()
                .map(|row| {
                    let lifted_at = rows::optional_timestamp(row, "lifted_at")?;
                    let reason: Option<String> = row.try_get("lift_reason").map_err(database("reading a row"))?;
                    Ok(BanRecord {
                        ban: ban_from_row(row)?,
                        lifted: lifted_at.zip(reason),
                    })
                })
                .collect()
        })
    }

    fn set_role(&self, account: AccountId, role: Role) -> RepoFuture<'_, ()> {
        Box::pin(async move {
            const SQL: &str = "UPDATE accounts SET role = $2 WHERE id = $1";
            let Some(id) = db_id(account.get()) else {
                return Err(RepoError::UnknownAccount);
            };
            let done = sqlx::query(SQL)
                .bind(id)
                .bind(role.code())
                .execute(self.pool())
                .await
                .map_err(database("setting a role"))?;
            if done.rows_affected() == 0 {
                return Err(RepoError::UnknownAccount);
            }
            Ok(())
        })
    }

    fn account_of_character<'a>(&'a self, name: &'a str) -> RepoFuture<'a, Option<CharacterAccount>> {
        Box::pin(async move {
            const SQL: &str = "SELECT a.id AS account_id, a.role, c.id AS character_id, c.name FROM characters c \
                               JOIN accounts a ON a.id = c.account_id \
                               WHERE lower(c.name) = lower($1) AND c.deleted_at IS NULL";
            let Some(row) = sqlx::query(SQL)
                .bind(name)
                .fetch_optional(self.pool())
                .await
                .map_err(database("finding a character's account"))?
            else {
                return Ok(None);
            };
            Ok(Some(CharacterAccount {
                account: AccountId::new(rows::value::<i64, u64>(&row, "account_id", "accounts.id")?),
                role: rows::parsed(&row, "role", "accounts.role", Role::from_code)?,
                character: CharacterId::new(rows::value::<i64, u64>(&row, "character_id", "characters.id")?),
                name: row.try_get("name").map_err(database("reading a row"))?,
            }))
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
                .bind(rows::ts(token.issued_at))
                .bind(rows::ts(token.expires_at))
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
                .bind(rows::ts(now))
                .bind(rows::ts(accept_until))
                .fetch_optional(self.pool())
                .await
                .map_err(database("redeeming a launcher token"))?;
            row.map(|row| rows::value::<i64, u64>(&row, "account_id", "launcher_tokens.account_id").map(AccountId::new))
                .transpose()
        })
    }
}
