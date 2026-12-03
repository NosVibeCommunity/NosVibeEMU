//! What only the PostgreSQL backend has: migrations, the schema's own checks, scratch databases.

use crate::support::{runtime, with_scratch};
use ids::{CharacterSlot, Gender, HairColor, HairStyle};
use persistence::scratch::{ScratchDatabase, admin_url};
use persistence::{
    AccountStatus, CharacterName, ClientPasswordDigest, Database, DatabaseConfig, LoginName, NewAccount, NewCharacter,
    RepoError, Role, StartingValues,
};
use sqlx::{Connection, PgConnection, Row};

/// A connection of its own to the database `name`, for statements the repositories never run.
async fn raw(name: &str) -> PgConnection {
    let options: sqlx::postgres::PgConnectOptions = admin_url().parse().unwrap();
    PgConnection::connect_with(&options.database(name)).await.unwrap()
}

#[test]
fn migrations_apply_once_and_are_recorded() {
    with_scratch(|scratch| {
        let database = scratch.database().clone();
        let name = scratch.name().to_owned();
        async move {
            // `create` migrated already; a second run (a server restart) applies nothing and succeeds.
            database.migrate().await.unwrap();
            let mut connection = raw(&name).await;
            let versions: Vec<i64> = sqlx::query("SELECT version FROM _sqlx_migrations WHERE success ORDER BY version")
                .fetch_all(&mut connection)
                .await
                .unwrap()
                .iter()
                .map(|row| row.get(0))
                .collect();
            assert_eq!(versions, (1..=Database::latest_migration()).collect::<Vec<_>>());
        }
    });
}

#[test]
fn a_newer_extra_version_is_refused_not_misread() {
    with_scratch(|scratch| {
        let repos = scratch.database().repositories();
        let name = scratch.name().to_owned();
        async move {
            let mut connection = raw(&name).await;
            let credential = crate::support::hasher()
                .hash(&ClientPasswordDigest::from_password("x"))
                .await
                .unwrap();
            let account = repos
                .accounts
                .create_account(NewAccount {
                    login: LoginName::new("owner").unwrap(),
                    credential,
                    role: Role::Player,
                    status: AccountStatus::Active,
                })
                .await
                .unwrap();
            let new = NewCharacter::new(
                account.id,
                CharacterSlot::new(0),
                CharacterName::new("Future").unwrap(),
                (Gender::Male, HairStyle::A, HairColor::new(0)),
                &StartingValues::adventurer(),
            );
            repos.characters.create_character(new).await.unwrap();
            // A newer server wrote version 2 with a field this one does not know.
            sqlx::query("UPDATE characters SET extra_version = 2, extra = extra || '{\"new_field\": 1}'")
                .execute(&mut connection)
                .await
                .unwrap();
            let read = repos.characters.list_characters(account.id).await;
            assert!(
                matches!(
                    read,
                    Err(RepoError::Corrupt {
                        column: "characters.extra"
                    })
                ),
                "{read:?}"
            );
        }
    });
}

#[test]
fn the_schema_refuses_what_the_types_refuse() {
    with_scratch(|scratch| {
        let name = scratch.name().to_owned();
        async move {
            let mut connection = raw(&name).await;
            for login in ["has space", "", "ünïcode"] {
                let insert = sqlx::query(
                    "INSERT INTO accounts (login, credential, role, status) VALUES ($1, '$argon2id$x', 0, 0)",
                )
                .bind(login)
                .execute(&mut connection)
                .await;
                assert!(insert.is_err(), "{login:?} was accepted");
            }
            let bad_role =
                sqlx::query("INSERT INTO accounts (login, credential, role, status) VALUES ('a', '$argon2id$x', 5, 0)")
                    .execute(&mut connection)
                    .await;
            assert!(bad_role.is_err());
            let plain =
                sqlx::query("INSERT INTO accounts (login, credential, role, status) VALUES ('a', 'deadbeef', 0, 0)")
                    .execute(&mut connection)
                    .await;
            assert!(plain.is_err(), "a credential that is not argon2id was accepted");
        }
    });
}

#[test]
fn a_scratch_database_is_gone_after_the_drop() {
    runtime().block_on(async {
        let scratch = ScratchDatabase::create().await.unwrap();
        let name = scratch.name().to_owned();
        assert!(name.starts_with(persistence::scratch::NAME_PREFIX));
        scratch.drop_database().await.unwrap();
        let mut admin = PgConnection::connect(&admin_url()).await.unwrap();
        let left: i64 = sqlx::query("SELECT count(*) FROM pg_database WHERE datname = $1")
            .bind(&name)
            .fetch_one(&mut admin)
            .await
            .unwrap()
            .get(0);
        assert_eq!(left, 0);
    });
}

#[test]
fn a_wrong_url_fails_at_connect() {
    runtime().block_on(async {
        let config = DatabaseConfig::new("not a url");
        assert!(Database::connect(&config).await.is_err());
    });
}
