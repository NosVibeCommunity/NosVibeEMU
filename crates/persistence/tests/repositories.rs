//! The repository suite: every backend gives these results (`docs/spec/characters/data.md`).

use crate::support::{both_backends, hasher};
use ids::{AccountId, CharacterId, CharacterSlot, Gender, HairColor, HairStyle};
use persistence::{
    Account, AccountStatus, Ban, CharacterName, ClientPasswordDigest, CreateAccountError, CreateCharacterError,
    LoginName, NewAccount, NewCharacter, RepoError, Repositories, Role, StartingValues, Timestamp,
};
use std::time::Duration;

both_backends!(
    accounts_are_found_by_exact_login_and_by_id,
    login_names_are_unique_without_case,
    case_folds_ascii_only_whatever_the_collation,
    roles_and_statuses_round_trip,
    the_stored_credential_verifies_only_the_right_password,
    a_ban_is_in_force_from_its_start_until_its_end,
    the_ban_that_ends_last_is_reported,
    lifted_bans_are_no_longer_in_force,
    a_ban_needs_an_existing_account,
    timestamps_beyond_double_precision_are_exact,
    the_earliest_timestamps_are_stored_by_both_backends,
    characters_are_listed_by_slot_per_account,
    a_created_character_reads_back_unchanged,
    slot_taken_and_name_taken_are_distinct,
    a_character_needs_an_existing_account,
    deletion_is_soft_and_frees_slot_and_name,
    concurrent_creations_with_one_name_let_exactly_one_win,
    concurrent_creations_in_one_slot_let_exactly_one_win,
    values_beyond_the_columns_are_refused,
);

const HOUR: Duration = Duration::from_secs(3600);

fn login(name: &str) -> LoginName {
    LoginName::new(name).expect("a valid login name")
}

fn slot(index: u8) -> CharacterSlot {
    CharacterSlot::new(index)
}

/// A point in time with a sub-millisecond part, so lost precision shows.
fn t0() -> Timestamp {
    Timestamp::from_unix_micros(1_764_720_000_123_457)
}

async fn account(repos: &Repositories, name: &str) -> Account {
    let credential = hasher()
        .hash(&ClientPasswordDigest::from_password("password"))
        .await
        .expect("hashing");
    repos
        .accounts
        .create_account(NewAccount {
            login: login(name),
            credential,
            role: Role::Player,
            status: AccountStatus::Active,
        })
        .await
        .expect("creating an account")
}

fn new_character(account: AccountId, index: u8, name: &str) -> NewCharacter {
    NewCharacter::new(
        account,
        slot(index),
        CharacterName::new(name).expect("a valid name"),
        (Gender::Female, HairStyle::B, HairColor::new(7)),
        &StartingValues::adventurer(),
    )
}

fn ban(account: AccountId, starts_at: Timestamp, ends_at: Option<Timestamp>, reason: &str) -> Ban {
    Ban {
        account,
        reason: reason.to_owned(),
        issued_by: "a game master".to_owned(),
        starts_at,
        ends_at,
    }
}

async fn accounts_are_found_by_exact_login_and_by_id(repos: Repositories) {
    let alice = account(&repos, "Alice").await;
    let bob = account(&repos, "bob").await;
    assert_ne!(alice.id, bob.id);

    let found = repos.accounts.find_by_login(&login("Alice")).await.unwrap();
    assert_eq!(found.as_ref(), Some(&alice));
    // The reference server's lookup compares the exact spelling.
    assert_eq!(repos.accounts.find_by_login(&login("alice")).await.unwrap(), None);
    assert_eq!(repos.accounts.find_by_login(&login("nobody")).await.unwrap(), None);

    assert_eq!(repos.accounts.find_by_id(bob.id).await.unwrap(), Some(bob));
    assert_eq!(repos.accounts.find_by_id(AccountId::new(0)).await.unwrap(), None);
    assert_eq!(repos.accounts.find_by_id(AccountId::new(u64::MAX)).await.unwrap(), None);
}

async fn login_names_are_unique_without_case(repos: Repositories) {
    let first = account(&repos, "Alice").await;
    let again = NewAccount {
        login: login("aLICE"),
        credential: first.credential.clone(),
        role: Role::Player,
        status: AccountStatus::Active,
    };
    let refused = repos.accounts.create_account(again).await;
    assert!(matches!(refused, Err(CreateAccountError::LoginTaken)), "{refused:?}");
    account(&repos, "Alice2").await;
}

/// Both backends fold ASCII case only, whatever the database's collation: under a Turkish collation `lower('I')` is a
/// dotless `ı`, so `I` and `i` would be two names there while the memory backend refuses the second.
async fn case_folds_ascii_only_whatever_the_collation(repos: Repositories) {
    let first = account(&repos, "Ivy").await;
    let again = NewAccount {
        login: login("ivy"),
        credential: first.credential.clone(),
        role: Role::Player,
        status: AccountStatus::Active,
    };
    let refused = repos.accounts.create_account(again).await;
    assert!(matches!(refused, Err(CreateAccountError::LoginTaken)), "{refused:?}");
    // A login still matches its exact spelling only.
    assert_eq!(
        repos.accounts.find_by_login(&login("Ivy")).await.unwrap(),
        Some(first.clone())
    );
    assert_eq!(repos.accounts.find_by_login(&login("ivy")).await.unwrap(), None);

    repos
        .characters
        .create_character(new_character(first.id, 0, "Iris"))
        .await
        .unwrap();
    let same_name = repos
        .characters
        .create_character(new_character(first.id, 1, "iRIS"))
        .await;
    assert!(
        matches!(same_name, Err(CreateCharacterError::NameTaken)),
        "{same_name:?}"
    );
}

/// The collation case on a Turkish database (the default database follows the server's locale).
mod postgres_turkish {
    #[test]
    fn case_folds_ascii_only_whatever_the_collation() {
        crate::support::on_postgres_turkish(super::case_folds_ascii_only_whatever_the_collation);
    }
}

async fn roles_and_statuses_round_trip(repos: Repositories) {
    let credential = hasher().hash(&ClientPasswordDigest::from_password("x")).await.unwrap();
    let roles = [
        Role::Player,
        Role::Moderator,
        Role::TrialGameMaster,
        Role::GameMaster,
        Role::Administrator,
    ];
    let statuses = [AccountStatus::Active, AccountStatus::Unconfirmed, AccountStatus::Closed];
    for (i, (role, status)) in roles.into_iter().zip(statuses.into_iter().cycle()).enumerate() {
        let created = repos
            .accounts
            .create_account(NewAccount {
                login: login(&format!("user{i}")),
                credential: credential.clone(),
                role,
                status,
            })
            .await
            .unwrap();
        let found = repos.accounts.find_by_id(created.id).await.unwrap().unwrap();
        assert_eq!((found.role, found.status), (role, status));
    }
    // The order of roles is the order of rights.
    assert!(Role::Player < Role::Moderator && Role::TrialGameMaster < Role::GameMaster);
}

async fn the_stored_credential_verifies_only_the_right_password(repos: Repositories) {
    let hasher = hasher();
    let typed = ClientPasswordDigest::from_password("hunter2");
    let credential = hasher.hash(&typed).await.unwrap();
    repos
        .accounts
        .create_account(NewAccount {
            login: login("carol"),
            credential,
            role: Role::Player,
            status: AccountStatus::Active,
        })
        .await
        .unwrap();
    let stored = repos
        .accounts
        .find_by_login(&login("carol"))
        .await
        .unwrap()
        .unwrap()
        .credential;

    // The login packet sends the digest as hex (compared without case); the channel handshake sends the password.
    let from_login = ClientPasswordDigest::from_hex(&sha512_hex_upper("hunter2")).unwrap();
    assert!(hasher.verify(&stored, &from_login).await.unwrap());
    assert!(hasher.verify(&stored, &typed).await.unwrap());
    assert!(
        !hasher
            .verify(&stored, &ClientPasswordDigest::from_password("hunter3"))
            .await
            .unwrap()
    );
    assert!(
        !hasher
            .verify(&stored, &ClientPasswordDigest::from_password("Hunter2"))
            .await
            .unwrap()
    );
}

/// SHA-512 of `password` in upper-case hex, as the client's login packet carries it.
fn sha512_hex_upper(password: &str) -> String {
    ClientPasswordDigest::from_password(password)
        .as_bytes()
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect()
}

async fn a_ban_is_in_force_from_its_start_until_its_end(repos: Repositories) {
    let dave = account(&repos, "dave").await;
    assert_eq!(repos.accounts.active_ban(dave.id, t0()).await.unwrap(), None);

    let end = t0().saturating_add(HOUR);
    let timed = ban(dave.id, t0(), Some(end), "spam");
    repos.accounts.add_ban(timed.clone()).await.unwrap();

    let before = Timestamp::from_unix_micros(t0().unix_micros() - 1);
    let last = Timestamp::from_unix_micros(end.unix_micros() - 1);
    assert_eq!(repos.accounts.active_ban(dave.id, before).await.unwrap(), None);
    assert_eq!(
        repos.accounts.active_ban(dave.id, t0()).await.unwrap().as_ref(),
        Some(&timed)
    );
    assert_eq!(
        repos.accounts.active_ban(dave.id, last).await.unwrap().as_ref(),
        Some(&timed)
    );
    // The end is exclusive.
    assert_eq!(repos.accounts.active_ban(dave.id, end).await.unwrap(), None);

    // Another account is not affected.
    let erin = account(&repos, "erin").await;
    assert_eq!(repos.accounts.active_ban(erin.id, t0()).await.unwrap(), None);
}

/// Timestamps past 2^53 microseconds (the year 2255), where a `double` loses the last microseconds, up to the largest
/// one: written, compared and read back exactly by both backends.
async fn timestamps_beyond_double_precision_are_exact(repos: Repositories) {
    let at = |micros: i64| Timestamp::from_unix_micros(micros);
    let edge = 1_i64 << 53;
    let hana = account(&repos, "hana").await;
    // An odd number of microseconds past 2^53 is not a `double`: rounding would end the ban a microsecond early.
    let timed = ban(hana.id, t0(), Some(at(edge + 1)), "until 2255");
    repos.accounts.add_ban(timed.clone()).await.unwrap();
    assert_eq!(repos.accounts.active_ban(hana.id, at(edge)).await.unwrap(), Some(timed));
    assert_eq!(repos.accounts.active_ban(hana.id, at(edge + 1)).await.unwrap(), None);

    // A ban that starts there is not in force a microsecond before.
    let ivan = account(&repos, "ivan").await;
    let later = ban(ivan.id, at(edge + 3), Some(at(i64::MAX)), "the longest");
    repos.accounts.add_ban(later.clone()).await.unwrap();
    assert_eq!(repos.accounts.active_ban(ivan.id, at(edge + 2)).await.unwrap(), None);
    assert_eq!(
        repos.accounts.active_ban(ivan.id, at(edge + 3)).await.unwrap(),
        Some(later.clone())
    );
    assert_eq!(
        repos.accounts.active_ban(ivan.id, at(i64::MAX - 1)).await.unwrap(),
        Some(later)
    );
    assert_eq!(repos.accounts.active_ban(ivan.id, at(i64::MAX)).await.unwrap(), None);
}

/// The earliest timestamps (council round 3: memory stored `i64::MIN` µs, PostgreSQL refused it as before the earliest
/// `timestamptz`): both backends accept and read back the whole range of [`Timestamp`] down to [`Timestamp::MIN`], and
/// below it there is nothing to store.
async fn the_earliest_timestamps_are_stored_by_both_backends(repos: Repositories) {
    let at = |micros: i64| Timestamp::from_unix_micros(micros);
    let jana = account(&repos, "jana").await;
    let ancient = ban(
        jana.id,
        at(i64::MIN),
        Some(at(i64::MIN).saturating_add(HOUR)),
        "since forever",
    );
    assert_eq!(ancient.starts_at, Timestamp::MIN);
    repos.accounts.add_ban(ancient.clone()).await.unwrap();
    assert_eq!(
        repos.accounts.active_ban(jana.id, at(i64::MIN)).await.unwrap(),
        Some(ancient.clone())
    );
    assert_eq!(
        repos
            .accounts
            .active_ban(jana.id, Timestamp::MIN.saturating_add(HOUR))
            .await
            .unwrap(),
        None
    );

    let karl = account(&repos, "karl").await;
    let edge = ban(
        karl.id,
        at(Timestamp::MIN.unix_micros() + 1),
        None,
        "from the second microsecond",
    );
    repos.accounts.add_ban(edge.clone()).await.unwrap();
    assert_eq!(repos.accounts.active_ban(karl.id, Timestamp::MIN).await.unwrap(), None);
    assert_eq!(
        repos.accounts.active_ban(karl.id, at(i64::MAX)).await.unwrap(),
        Some(edge)
    );
}

async fn the_ban_that_ends_last_is_reported(repos: Repositories) {
    let frank = account(&repos, "frank").await;
    let short = ban(frank.id, t0(), Some(t0().saturating_add(HOUR)), "short");
    let long = ban(frank.id, t0(), Some(t0().saturating_add(HOUR * 24)), "long");
    repos.accounts.add_ban(short).await.unwrap();
    repos.accounts.add_ban(long.clone()).await.unwrap();
    assert_eq!(repos.accounts.active_ban(frank.id, t0()).await.unwrap(), Some(long));

    let permanent = ban(frank.id, t0(), None, "for good");
    repos.accounts.add_ban(permanent.clone()).await.unwrap();
    assert_eq!(
        repos.accounts.active_ban(frank.id, t0()).await.unwrap(),
        Some(permanent)
    );
}

async fn lifted_bans_are_no_longer_in_force(repos: Repositories) {
    let gina = account(&repos, "gina").await;
    let ended = ban(gina.id, t0(), Some(t0().saturating_add(HOUR)), "over");
    let current = ban(gina.id, t0(), None, "current");
    let later = ban(gina.id, t0().saturating_add(HOUR * 48), None, "scheduled");
    for b in [ended, current, later] {
        repos.accounts.add_ban(b).await.unwrap();
    }
    let now = t0().saturating_add(HOUR * 2);
    assert!(repos.accounts.active_ban(gina.id, now).await.unwrap().is_some());
    // The ended ban stays as it is; the current and the scheduled one are lifted.
    assert_eq!(
        repos.accounts.lift_bans(gina.id, "appeal accepted", now).await.unwrap(),
        2
    );
    assert_eq!(repos.accounts.active_ban(gina.id, now).await.unwrap(), None);
    let after_schedule = t0().saturating_add(HOUR * 72);
    assert_eq!(repos.accounts.active_ban(gina.id, after_schedule).await.unwrap(), None);
    assert_eq!(repos.accounts.lift_bans(gina.id, "again", now).await.unwrap(), 0);
}

async fn a_ban_needs_an_existing_account(repos: Repositories) {
    for id in [AccountId::new(404), AccountId::new(u64::MAX)] {
        let refused = repos.accounts.add_ban(ban(id, t0(), None, "ghost")).await;
        assert!(matches!(refused, Err(RepoError::UnknownAccount)), "{refused:?}");
    }
}

async fn characters_are_listed_by_slot_per_account(repos: Repositories) {
    let owner = account(&repos, "owner").await;
    let other = account(&repos, "other").await;
    assert_eq!(repos.characters.list_characters(owner.id).await.unwrap(), Vec::new());

    for (index, name) in [(3, "Third"), (0, "First"), (2, "Second")] {
        repos
            .characters
            .create_character(new_character(owner.id, index, name))
            .await
            .unwrap();
    }
    repos
        .characters
        .create_character(new_character(other.id, 1, "Elsewhere"))
        .await
        .unwrap();

    let listed = repos.characters.list_characters(owner.id).await.unwrap();
    let slots: Vec<(u8, &str)> = listed.iter().map(|c| (c.slot.get(), c.name.as_str())).collect();
    assert_eq!(slots, [(0, "First"), (2, "Second"), (3, "Third")]);
    assert!(listed.iter().all(|c| c.account == owner.id));
}

async fn a_created_character_reads_back_unchanged(repos: Repositories) {
    let owner = account(&repos, "owner").await;
    let mut new = new_character(owner.id, 1, "Hero_01");
    // Every core column away from its default, and the extremes of the unsigned ones.
    new.stats.level = u8::MAX;
    new.stats.level_xp = u64::try_from(i64::MAX).unwrap();
    new.stats.hero_level = 3;
    new.stats.hp = u32::MAX;
    new.stats.mp = 0;
    new.stats.gold = 1_000_000_000;
    new.stats.reputation = -5;
    new.stats.position.x = u16::MAX;
    new.stats.extra.dignity = -12.5;
    new.stats.extra.options.hide_hat = true;

    let created = repos.characters.create_character(new.clone()).await.unwrap();
    assert_eq!(created.save_version, 0);
    assert_eq!(
        (created.account, created.slot, &created.name),
        (owner.id, new.slot, &new.name)
    );
    assert_eq!(created.stats, new.stats);

    let read = repos.characters.character_in_slot(owner.id, slot(1)).await.unwrap();
    assert_eq!(read.as_ref(), Some(&created));
    assert_eq!(
        repos.characters.character_in_slot(owner.id, slot(0)).await.unwrap(),
        None
    );
}

async fn slot_taken_and_name_taken_are_distinct(repos: Repositories) {
    let owner = account(&repos, "owner").await;
    let other = account(&repos, "other").await;
    repos
        .characters
        .create_character(new_character(owner.id, 0, "Taken"))
        .await
        .unwrap();

    let same_slot = repos
        .characters
        .create_character(new_character(owner.id, 0, "Fresh"))
        .await;
    assert!(
        matches!(same_slot, Err(CreateCharacterError::SlotTaken)),
        "{same_slot:?}"
    );

    // Names compare without case, across accounts.
    for (account, index) in [(owner.id, 1), (other.id, 0)] {
        let same_name = repos
            .characters
            .create_character(new_character(account, index, "tAKEN"))
            .await;
        assert!(
            matches!(same_name, Err(CreateCharacterError::NameTaken)),
            "{same_name:?}"
        );
    }

    // Both taken: the slot is reported, as the reference server checks it first.
    let both = repos
        .characters
        .create_character(new_character(owner.id, 0, "Taken"))
        .await;
    assert!(matches!(both, Err(CreateCharacterError::SlotTaken)), "{both:?}");

    assert_eq!(repos.characters.list_characters(owner.id).await.unwrap().len(), 1);
    assert_eq!(repos.characters.list_characters(other.id).await.unwrap().len(), 0);
}

async fn a_character_needs_an_existing_account(repos: Repositories) {
    for id in [AccountId::new(404), AccountId::new(u64::MAX)] {
        let refused = repos.characters.create_character(new_character(id, 0, "Orphan")).await;
        assert!(
            matches!(refused, Err(CreateCharacterError::Repo(RepoError::UnknownAccount))),
            "{refused:?}"
        );
    }
}

async fn deletion_is_soft_and_frees_slot_and_name(repos: Repositories) {
    let owner = account(&repos, "owner").await;
    let first = repos
        .characters
        .create_character(new_character(owner.id, 2, "Griffin"))
        .await
        .unwrap();

    assert_eq!(
        repos
            .characters
            .delete_character(owner.id, slot(1), t0())
            .await
            .unwrap(),
        None
    );
    let deleted = repos
        .characters
        .delete_character(owner.id, slot(2), t0())
        .await
        .unwrap();
    assert_eq!(deleted, Some(first.id));
    assert_eq!(
        repos
            .characters
            .delete_character(owner.id, slot(2), t0())
            .await
            .unwrap(),
        None
    );
    assert_eq!(
        repos.characters.character_in_slot(owner.id, slot(2)).await.unwrap(),
        None
    );
    assert_eq!(repos.characters.list_characters(owner.id).await.unwrap(), Vec::new());

    // Slot and name are free again; the new character gets a new ID (the old row still exists).
    let second = repos
        .characters
        .create_character(new_character(owner.id, 2, "GRIFFIN"))
        .await
        .unwrap();
    assert_ne!(second.id, first.id);
    assert!(second.id > first.id);

    // Another account cannot delete it.
    let thief = account(&repos, "thief").await;
    assert_eq!(
        repos
            .characters
            .delete_character(thief.id, slot(2), t0())
            .await
            .unwrap(),
        None
    );
    assert_eq!(repos.characters.list_characters(owner.id).await.unwrap(), vec![second]);
}

async fn concurrent_creations_with_one_name_let_exactly_one_win(repos: Repositories) {
    let mut accounts = Vec::new();
    for i in 0..8 {
        accounts.push(account(&repos, &format!("racer{i}")).await);
    }
    let tasks: Vec<_> = accounts
        .iter()
        .map(|a| {
            let (repos, new) = (repos.clone(), new_character(a.id, 0, "Unique"));
            tokio::spawn(async move { repos.characters.create_character(new).await })
        })
        .collect();
    let mut won = Vec::new();
    for task in tasks {
        match task.await.unwrap() {
            Ok(character) => won.push(character.id),
            Err(CreateCharacterError::NameTaken) => {}
            Err(e) => panic!("unexpected error: {e:?}"),
        }
    }
    assert_eq!(won.len(), 1, "{won:?}");
}

async fn concurrent_creations_in_one_slot_let_exactly_one_win(repos: Repositories) {
    let owner = account(&repos, "owner").await;
    let tasks: Vec<_> = (0..8)
        .map(|i| {
            let (repos, new) = (repos.clone(), new_character(owner.id, 3, &format!("Contender{i}")));
            tokio::spawn(async move { repos.characters.create_character(new).await })
        })
        .collect();
    let mut won: Vec<CharacterId> = Vec::new();
    for task in tasks {
        match task.await.unwrap() {
            Ok(character) => won.push(character.id),
            Err(CreateCharacterError::SlotTaken) => {}
            Err(e) => panic!("unexpected error: {e:?}"),
        }
    }
    assert_eq!(won.len(), 1, "{won:?}");
    assert_eq!(repos.characters.list_characters(owner.id).await.unwrap().len(), 1);
}

async fn values_beyond_the_columns_are_refused(repos: Repositories) {
    let owner = account(&repos, "owner").await;
    let mut new = new_character(owner.id, 0, "Rich");
    new.stats.gold = u64::MAX;
    let refused = repos.characters.create_character(new).await;
    assert!(
        matches!(
            refused,
            Err(CreateCharacterError::Repo(RepoError::Unstorable {
                column: "characters.gold"
            }))
        ),
        "{refused:?}"
    );

    // Reference server: character creation refuses a slot above 3; the schema has four slots.
    let beyond = repos
        .characters
        .create_character(new_character(owner.id, 4, "Fifth"))
        .await;
    assert!(
        matches!(
            beyond,
            Err(CreateCharacterError::Repo(RepoError::Unstorable {
                column: "characters.slot"
            }))
        ),
        "{beyond:?}"
    );
    assert!(
        repos
            .characters
            .create_character(new_character(owner.id, 3, "Fourth"))
            .await
            .is_ok()
    );
    assert_eq!(repos.characters.list_characters(owner.id).await.unwrap().len(), 1);

    // A non-finite dignity has no JSON form (it would be stored as `null` and every later read would fail).
    for dignity in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let mut new = new_character(owner.id, 0, "Odd");
        new.stats.extra.dignity = dignity;
        let refused = repos.characters.create_character(new).await;
        assert!(
            matches!(
                refused,
                Err(CreateCharacterError::Repo(RepoError::Unstorable {
                    column: "characters.extra.dignity"
                }))
            ),
            "{dignity}: {refused:?}"
        );
    }
    assert_eq!(repos.characters.list_characters(owner.id).await.unwrap().len(), 1);
}
