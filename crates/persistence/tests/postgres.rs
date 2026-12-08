//! What only the PostgreSQL backend has: migrations, the schema's own checks, scratch databases.

use crate::support::{runtime, with_scratch};
use ids::{CharacterSlot, Gender, HairColor, HairStyle};
use persistence::scratch::{ScratchDatabase, admin_url};
use persistence::{
    AccountStatus, CharacterName, CharacterSnapshot, ClientPasswordDigest, Database, DatabaseConfig, LoginName,
    NewAccount, NewCharacter, RepoError, Role, SaveCharacterError, StartingValues,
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
            assert_eq!(versions, Database::migration_versions().collect::<Vec<_>>());
            assert_eq!(versions.last().copied(), Some(Database::latest_migration()));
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
            // A newer server wrote version 4 with a field this one does not know.
            sqlx::query("UPDATE characters SET extra_version = 4, extra = extra || '{\"new_field\": 1}'")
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

/// `extra` version 1 (Phase 1 to 3) reads as version 4 without tattoos, skills, quick bar or buffs; version 2 (Phase 4)
/// without skills, quick bar or buffs; version 3 (Phase 5) without the refill day; `lines` version 1 reads as version 2
/// (no card progress); `lines` of a newer version is refused.
#[test]
fn older_extra_reads_and_newer_lines_are_refused() {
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
                CharacterName::new("Old").unwrap(),
                (Gender::Male, HairStyle::A, HairColor::new(0)),
                // A worn weapon: its row's lines are what the test makes newer.
                &StartingValues {
                    items: vec![persistence::NewItem {
                        place: persistence::ItemPlace::Worn(ids::EquipSlot::MainWeapon),
                        values: persistence::ItemValues::new(ids::ItemVnum::new(1), 1),
                    }],
                    ..StartingValues::adventurer()
                },
            );
            let created = repos.characters.create_character(new).await.unwrap();
            sqlx::query("UPDATE characters SET extra_version = 3, extra = extra - 'sp_refilled_day'")
                .execute(&mut connection)
                .await
                .unwrap();
            let read = repos.characters.list_characters(account.id).await.unwrap();
            assert_eq!(read[0].stats, created.stats, "version 3");
            sqlx::query("UPDATE characters SET extra_version = 2, extra = extra - 'skills' - 'quick_bar' - 'buffs'")
                .execute(&mut connection)
                .await
                .unwrap();
            let read = repos.characters.list_characters(account.id).await.unwrap();
            assert_eq!(read[0].stats, created.stats, "version 2");
            sqlx::query("UPDATE characters SET extra_version = 1, extra = extra - 'tattoos'")
                .execute(&mut connection)
                .await
                .unwrap();
            let read = repos.characters.list_characters(account.id).await.unwrap();
            assert_eq!(read[0].stats, created.stats, "version 1");

            sqlx::query("UPDATE items SET lines = '{\"fairy_rate\": 3}', lines_version = 1 WHERE place = 100")
                .execute(&mut connection)
                .await
                .unwrap();
            let read = repos.characters.list_characters(account.id).await.unwrap();
            assert_eq!(read[0].items[0].values.lines.fairy_rate, Some(3), "lines version 1");
            sqlx::query("UPDATE items SET lines = '{\"future\": 1}', lines_version = 3 WHERE place = 100")
                .execute(&mut connection)
                .await
                .unwrap();
            let read = repos.characters.list_characters(account.id).await;
            assert!(
                matches!(read, Err(RepoError::Corrupt { column: "items.lines" })),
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

/// How many databases are named `name`.
async fn databases_named(name: &str) -> i64 {
    let mut admin = PgConnection::connect(&admin_url()).await.unwrap();
    sqlx::query("SELECT count(*) FROM pg_database WHERE datname = $1")
        .bind(name)
        .fetch_one(&mut admin)
        .await
        .unwrap()
        .get(0)
}

/// How many server processes ran (or run) the creation of the database `name`, as their last statement.
async fn creators(name: &str) -> i64 {
    let mut admin = PgConnection::connect(&admin_url()).await.unwrap();
    sqlx::query("SELECT count(*) FROM pg_stat_activity WHERE query LIKE $1")
        .bind(format!("CREATE DATABASE \"{name}\"%"))
        .fetch_one(&mut admin)
        .await
        .unwrap()
        .get(0)
}

#[test]
fn a_slot_drops_what_its_creation_may_have_made() {
    use persistence::scratch::ScratchSlot;
    runtime().block_on(async {
        // Made, then abandoned by its caller (a start cut short after the creation): the slot still drops it by name.
        let slot = ScratchSlot::new();
        let made = slot.create("").await.unwrap();
        made.database().close().await;
        assert!(slot.attempted());
        assert_eq!(databases_named(slot.name()).await, 1);
        slot.discard().await.unwrap();
        assert_eq!(databases_named(slot.name()).await, 0);
        // Refused by the server after it was sent: nothing to drop, and dropping nothing is fine.
        let refused = ScratchSlot::new();
        assert!(refused.create("LOCALE 'no-such-locale'").await.is_err());
        assert!(refused.attempted());
        refused.discard().await.unwrap();
        assert_eq!(databases_named(refused.name()).await, 0);
    });
}

/// Council B R5: a creation whose caller stopped waiting (a signal drops the future) still runs on the server, which
/// does not notice the closed connection before the statement ends. Here it waits (PostgreSQL waits up to 5 s for the
/// other sessions of its template to leave): a drop before it ended found nothing, and the creation committed after
/// it. Council B S4: the creation's process may as well look idle with the statement unread in its socket, and run it
/// after; so the discard terminates that process and waits until it is gone, not merely idle, before the drop: no
/// process that sent the creation is left when the discard returns, and nothing is created after it.
#[test]
fn a_creation_cut_short_while_it_runs_on_the_server_leaves_nothing() {
    use persistence::scratch::{ScratchDatabase, ScratchSlot};
    runtime().block_on(async {
        let template = ScratchDatabase::create().await.unwrap();
        // A session on the template holds the creation from it.
        let holding = PgConnection::connect(template.url()).await.unwrap();
        let options: &'static str = Box::leak(format!("TEMPLATE \"{}\"", template.name()).into_boxed_str());
        let slot = ScratchSlot::new();
        let cut = tokio::time::timeout(std::time::Duration::from_millis(1000), slot.create(options)).await;
        assert!(cut.is_err(), "the creation waits for the template's session");
        assert!(slot.attempted());
        assert_eq!(creators(slot.name()).await, 1, "the creation runs on");
        slot.discard().await.unwrap();
        assert_eq!(creators(slot.name()).await, 0, "the creation's process is gone");
        // The template is free now: a creation still running would go on and commit.
        holding.close().await.unwrap();
        template.database().close().await;
        tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
        let left = databases_named(slot.name()).await;
        if left > 0 {
            slot.discard().await.unwrap();
        }
        template.drop_database().await.unwrap();
        assert_eq!(left, 0, "the creation committed after the discard");
    });
}

/// A listener that accepts connections and never says anything; its address.
fn silent_listener() -> std::net::SocketAddr {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        let held: Vec<_> = listener.incoming().take(4).collect();
        std::thread::sleep(std::time::Duration::from_secs(60));
        drop(held);
    });
    addr
}

#[test]
fn a_slot_never_sent_has_nothing_to_drop_and_its_connection_wait_is_bounded() {
    use persistence::scratch::{ADMIN_CONNECT_WAIT, ScratchSlot};
    runtime().block_on(async {
        // A server that accepts and never speaks PostgreSQL: the creation gives up at the connection wait, before it
        // sent anything, so the discard does not even connect (it would wait again, and fail).
        let slot = ScratchSlot::at(format!("postgres://scratch@{}/postgres", silent_listener()));
        let started = std::time::Instant::now();
        let error = slot.create("").await.unwrap_err();
        let took = started.elapsed();
        assert!(
            took >= ADMIN_CONNECT_WAIT && took < ADMIN_CONNECT_WAIT * 2,
            "{took:?}: {error}"
        );
        assert!(!slot.attempted());
        let started = std::time::Instant::now();
        slot.discard().await.unwrap();
        assert!(started.elapsed() < std::time::Duration::from_secs(1));
    });
}

/// The administration URL as a test environment may give it, with the database named by a `dbname` parameter (which
/// PostgreSQL's URL reader applies after the path): the scratch database's URL still connects to the scratch database,
/// not to the administration database (council K2).
fn with_dbname(admin: &str) -> String {
    let separator = if admin.contains('?') { '&' } else { '?' };
    format!("{admin}{separator}dbname=postgres&application_name=scratch-test")
}

#[test]
fn a_shown_url_carries_no_credentials() {
    use persistence::scratch::{DEFAULT_ADMIN_URL, without_credentials};
    let cases = [
        // The default (a socket, no credentials) is shown as it is.
        (DEFAULT_ADMIN_URL, DEFAULT_ADMIN_URL),
        (
            "postgres://someone:s3cret@db.example:6543/postgres?sslmode=disable",
            "postgres://db.example:6543/postgres?sslmode=disable",
        ),
        // A password with an `@` in it: the user info ends at the last one.
        ("postgres://u:p@ss@db/x", "postgres://db/x"),
        ("postgresql://only-user@db", "postgresql://db"),
        (
            "postgres:///postgres?host=/run&password=s3cret&port=5433&PASSWORD=again#frag",
            "postgres:///postgres?host=/run&port=5433#frag",
        ),
        ("postgres://db/x?password=s3cret", "postgres://db/x"),
        // A percent-encoded name is the same parameter to the URL reader, in any case.
        (
            "postgres://db/x?pass%77ord=s3cret&sslmode=disable",
            "postgres://db/x?sslmode=disable",
        ),
        ("postgres://db/x?%50ASSWORD=s3cret", "postgres://db/x"),
        ("postgres://db/x?%70%61%73%73%77%6F%72%64=s3cret#f", "postgres://db/x#f"),
        // Every repeat goes, and a parameter that only looks alike stays.
        (
            "postgres://db/x?password=a&port=5433&password=b&passwords=c&password",
            "postgres://db/x?port=5433&passwords=c",
        ),
        // User info with an encoded `@` and a `#` in a fragment after a password.
        (
            "postgres://u%40x:p%40ss@db/x?password=s#password=t",
            "postgres://db/x#password=t",
        ),
        // A URL that does not parse (a bad port) is not shown.
        (
            "postgres://u:s3cret@db:notaport/x",
            "the URL in NOSVIBE_TEST_DATABASE_URL",
        ),
        ("host=db password=s3cret", "the URL in NOSVIBE_TEST_DATABASE_URL"),
    ];
    for (url, shown) in cases {
        assert_eq!(without_credentials(url), shown, "{url}");
    }
    // The database error of a URL that does not parse does not show it either.
    let error = DatabaseConfig::new("postgres://u:s3cret@db:notaport/x");
    let error = runtime().block_on(Database::connect(&error)).expect_err("a bad port");
    let shown = format!("{error} {:?}", std::error::Error::source(&error));
    assert!(!shown.contains("s3cret"), "{shown}");
}

#[test]
fn a_scratch_url_names_the_scratch_database_whatever_the_admin_url_says() {
    // Without a server: the parsed URL names the scratch database and keeps the rest.
    let admin = "postgres://someone:pw@db.example:6543/postgres?dbname=template1&sslmode=disable&application_name=x";
    let url = persistence::scratch::database_url(admin, "nosvibe_scratch_9").unwrap();
    let options: sqlx::postgres::PgConnectOptions = url.parse().unwrap();
    assert_eq!(options.get_database(), Some("nosvibe_scratch_9"), "{url}");
    assert_eq!(
        (options.get_host(), options.get_port(), options.get_username()),
        ("db.example", 6543, "someone"),
        "{url}"
    );
    assert_eq!(options.get_application_name(), Some("x"), "{url}");
    assert!(url.contains("pw"), "the password is kept: {url}");
    let socket = "postgres:///?dbname=postgres&host=/var/run/postgresql&port=5433";
    let url = persistence::scratch::database_url(socket, "nosvibe_scratch_9").unwrap();
    let options: sqlx::postgres::PgConnectOptions = url.parse().unwrap();
    assert_eq!(options.get_database(), Some("nosvibe_scratch_9"), "{url}");
    assert_eq!(
        (
            options.get_socket().map(|p| p.display().to_string()),
            options.get_port()
        ),
        (Some("/var/run/postgresql".to_owned()), 5433),
        "{url}"
    );
    assert!(persistence::scratch::database_url("not a url", "x").is_err());

    // On the server: a connection with the URL lands in the scratch database.
    with_scratch(|scratch| {
        let name = scratch.name().to_owned();
        let url = persistence::scratch::database_url(&with_dbname(&admin_url()), &name).unwrap();
        let own = scratch.url().to_owned();
        async move {
            for url in [url, own] {
                let mut connection = PgConnection::connect(&url).await.unwrap();
                let current: String = sqlx::query("SELECT current_database()")
                    .fetch_one(&mut connection)
                    .await
                    .unwrap()
                    .get(0);
                assert_eq!(current, name, "{url}");
            }
        }
    });
}

#[test]
fn a_wrong_url_fails_at_connect() {
    runtime().block_on(async {
        let config = DatabaseConfig::new("not a url");
        assert!(Database::connect(&config).await.is_err());
    });
}

/// Council round 1 of Phase 2: the save classified a refused update from the statement's snapshot, older than the row
/// the update saw. A soft delete that committed while the save waited on the row's lock made the update skip the
/// row (deleted) while the classification still saw it live: `Stale` instead of `UnknownCharacter`. Existence,
/// deletion and version now come from the same locked row.
#[test]
fn a_save_racing_a_soft_delete_reports_the_character_gone() {
    with_scratch(|scratch| {
        let repos = scratch.database().repositories();
        let name = scratch.name().to_owned();
        async move {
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
                CharacterName::new("Racer").unwrap(),
                (Gender::Male, HairStyle::A, HairColor::new(0)),
                &StartingValues::adventurer(),
            );
            let character = repos.characters.create_character(new).await.unwrap();

            // Another session deletes the character and holds the row's lock until it commits.
            let mut deleter = raw(&name).await;
            sqlx::query("BEGIN").execute(&mut deleter).await.unwrap();
            sqlx::query("UPDATE characters SET deleted_at = now() WHERE id = $1")
                .bind(i64::try_from(character.id.get()).unwrap())
                .execute(&mut deleter)
                .await
                .unwrap();

            let snapshot = CharacterSnapshot::of_stats(character.id, character.stats.clone());
            let save = tokio::spawn({
                let repos = repos.clone();
                async move { repos.characters.save_character(snapshot, 1).await }
            });
            // The save waits on the lock: its statement started before the delete committed.
            let mut watcher = raw(&name).await;
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            loop {
                let waiting: i64 = sqlx::query(
                    "SELECT count(*) FROM pg_stat_activity WHERE datname = current_database() AND wait_event_type = \
                     'Lock'",
                )
                .fetch_one(&mut watcher)
                .await
                .unwrap()
                .get(0);
                if waiting > 0 {
                    break;
                }
                assert!(
                    std::time::Instant::now() < deadline,
                    "the save never waited on the lock"
                );
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
            sqlx::query("COMMIT").execute(&mut deleter).await.unwrap();

            let saved = save.await.unwrap();
            assert!(matches!(saved, Err(SaveCharacterError::UnknownCharacter)), "{saved:?}");
        }
    });
}
