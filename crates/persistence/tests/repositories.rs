//! The repository suite: every backend gives these results (`docs/spec/characters/data.md`).

use crate::support::{both_backends, hasher};
use ids::{AccountId, CharacterId, CharacterSlot, Class, Gender, HairColor, HairStyle, MapId};
use persistence::{
    Account, AccountStatus, BAN_HISTORY, Ban, BanRecord, Character, CharacterAccount, CharacterName, CharacterSnapshot,
    ClientPasswordDigest, CreateAccountError, CreateCharacterError, LoginName, NewAccount, NewCharacter, Position,
    ReplaceAccount, ReplaceCharactersError, RepoError, Repositories, Role, SaveCharacterError, SavedLooks,
    StartingValues, Timestamp,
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
    a_save_writes_what_changes_in_play_and_nothing_else,
    a_save_with_looks_writes_the_class_gender_and_hair,
    a_save_must_carry_a_version_above_the_stored_one,
    a_save_of_a_missing_or_deleted_character_is_refused,
    a_save_refuses_values_beyond_the_columns,
    of_concurrent_saves_the_highest_version_stays,
    a_replacement_creates_the_account_and_fills_its_slots,
    a_replacement_deletes_the_listed_slots_and_frees_their_names,
    a_refused_replacement_changes_nothing,
    characters_are_counted_per_map_without_the_deleted,
    the_ban_history_is_newest_first_with_its_lifts,
    a_role_is_set_on_an_existing_account,
    a_character_names_its_account,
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
    new.stats
        .extra
        .options
        .set(persistence::CharacterOptions::HIDE_HAT, true);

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
    assert_eq!(
        repos.characters.list_characters(owner.id).await.unwrap(),
        worn_only(&[second])
    );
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

/// A snapshot of `character` with every saved value away from what it was created with.
fn moved(character: &Character, x: u16) -> CharacterSnapshot {
    let mut stats = character.stats.clone();
    stats.level = 42;
    stats.level_xp = 1_234;
    stats.job_level = 7;
    stats.job_level_xp = 56;
    stats.hero_level = 2;
    stats.hero_xp = 9;
    stats.hp = 777;
    stats.mp = 0;
    stats.gold = u64::try_from(i64::MAX).unwrap();
    stats.reputation = -40;
    stats.position = Position {
        map: MapId::new(145),
        x,
        y: u16::MAX,
    };
    stats.extra.dignity = -3.5;
    stats.extra.sp_points = 10_000;
    // Version 4: quick bars per morph, the refill day.
    stats.extra.sp_refilled_day = 20_430;
    let hidden = stats.extra.options.hide_hat();
    stats
        .extra
        .options
        .set(persistence::CharacterOptions::HIDE_HAT, !hidden);
    // Version 3: skills, the quick bar, saved buffs.
    stats.extra.skills = vec![200, 201, 220];
    stats.extra.quick_bar = vec![persistence::StoredQuickSlot {
        morph: 2,
        bar: 1,
        slot: 29,
        kind: 1,
        group: 1,
        value: -1,
    }];
    stats.extra.buffs = vec![persistence::StoredBuff {
        card: 4_462,
        level: 99,
        remaining_ms: 3_600_000,
    }];
    CharacterSnapshot::of_stats(character.id, stats)
}

async fn stored_character(repos: &Repositories, character: &Character) -> Character {
    stored(repos, character).await
}

async fn stored(repos: &Repositories, character: &Character) -> Character {
    repos
        .characters
        .character_in_slot(character.account, character.slot)
        .await
        .unwrap()
        .expect("the character is stored")
}

async fn a_save_writes_what_changes_in_play_and_nothing_else(repos: Repositories) {
    let owner = account(&repos, "owner").await;
    let created = repos
        .characters
        .create_character(new_character(owner.id, 1, "Saver"))
        .await
        .unwrap();
    let neighbour = repos
        .characters
        .create_character(new_character(owner.id, 2, "Neighbour"))
        .await
        .unwrap();
    let snapshot = moved(&created, 12);
    repos.characters.save_character(snapshot.clone(), 1).await.unwrap();

    let read = stored(&repos, &created).await;
    assert_eq!(read.stats, snapshot.stats);
    assert_eq!(read.save_version, 1);
    // Who the character is stays as created.
    assert_eq!(
        (read.id, read.account, read.slot, &read.name, read.class, read.gender),
        (
            created.id,
            created.account,
            created.slot,
            &created.name,
            created.class,
            created.gender
        )
    );
    assert_eq!(
        (read.hair_style, read.hair_color),
        (created.hair_style, created.hair_color)
    );
    // Another character of the account is untouched.
    assert_eq!(stored(&repos, &neighbour).await, neighbour);
}

/// A game master's `player.class`, `player.gender`, `player.hair_style` and `player.hair_color` reach the store
/// with the save's looks (`docs/spec/world/visibility.md` §5); a save without looks leaves them.
async fn a_save_with_looks_writes_the_class_gender_and_hair(repos: Repositories) {
    let owner = account(&repos, "owner").await;
    let created = repos
        .characters
        .create_character(new_character(owner.id, 1, "Looker"))
        .await
        .unwrap();
    let looks = SavedLooks {
        class: Class::Mage,
        gender: match created.gender {
            Gender::Male => Gender::Female,
            Gender::Female => Gender::Male,
        },
        hair_style: HairStyle::new(13),
        hair_color: HairColor::new(127),
    };
    let mut snapshot = moved(&created, 3);
    snapshot.looks = Some(looks);
    repos.characters.save_character(snapshot, 1).await.unwrap();
    let read = stored(&repos, &created).await;
    assert_eq!(
        SavedLooks {
            class: read.class,
            gender: read.gender,
            hair_style: read.hair_style,
            hair_color: read.hair_color
        },
        looks
    );
    repos.characters.save_character(moved(&created, 4), 2).await.unwrap();
    let again = stored(&repos, &created).await;
    assert_eq!(
        (again.class, again.gender, again.hair_color),
        (read.class, read.gender, read.hair_color)
    );
}

async fn a_save_must_carry_a_version_above_the_stored_one(repos: Repositories) {
    let owner = account(&repos, "owner").await;
    let created = repos
        .characters
        .create_character(new_character(owner.id, 0, "Versioned"))
        .await
        .unwrap();
    // A new character has version 0: a save of version 0 is not above it.
    let zero = repos.characters.save_character(moved(&created, 1), 0).await;
    assert!(matches!(zero, Err(SaveCharacterError::Stale)), "{zero:?}");
    assert_eq!(stored(&repos, &created).await, created);

    // Versions may skip numbers.
    repos.characters.save_character(moved(&created, 5), 5).await.unwrap();
    for (version, x) in [(5, 6), (4, 7), (1, 8)] {
        let late = repos.characters.save_character(moved(&created, x), version).await;
        assert!(matches!(late, Err(SaveCharacterError::Stale)), "{version}: {late:?}");
    }
    let read = stored(&repos, &created).await;
    assert_eq!((read.save_version, read.stats.position.x), (5, 5));

    repos.characters.save_character(moved(&created, 9), 6).await.unwrap();
    let read = stored(&repos, &created).await;
    assert_eq!((read.save_version, read.stats.position.x), (6, 9));
}

async fn a_save_of_a_missing_or_deleted_character_is_refused(repos: Repositories) {
    let owner = account(&repos, "owner").await;
    let created = repos
        .characters
        .create_character(new_character(owner.id, 0, "Ghost"))
        .await
        .unwrap();
    for id in [CharacterId::new(404), CharacterId::new(0), CharacterId::new(u64::MAX)] {
        let snapshot = CharacterSnapshot {
            id,
            ..moved(&created, 1)
        };
        let refused = repos.characters.save_character(snapshot, 1).await;
        assert!(
            matches!(refused, Err(SaveCharacterError::UnknownCharacter)),
            "{id}: {refused:?}"
        );
    }

    repos
        .characters
        .delete_character(owner.id, slot(0), t0())
        .await
        .unwrap();
    let refused = repos.characters.save_character(moved(&created, 1), 1).await;
    assert!(
        matches!(refused, Err(SaveCharacterError::UnknownCharacter)),
        "{refused:?}"
    );
}

async fn a_save_refuses_values_beyond_the_columns(repos: Repositories) {
    let owner = account(&repos, "owner").await;
    let created = repos
        .characters
        .create_character(new_character(owner.id, 0, "Bounded"))
        .await
        .unwrap();
    let mut rich = moved(&created, 1);
    rich.stats.gold = u64::MAX;
    let mut strange = moved(&created, 1);
    strange.stats.extra.dignity = f32::NAN;
    let cases = [
        (rich, 1, "characters.gold"),
        (strange, 1, "characters.extra.dignity"),
        (moved(&created, 1), u64::MAX, "characters.save_version"),
    ];
    for (snapshot, version, expected) in cases {
        let refused = repos.characters.save_character(snapshot, version).await;
        assert!(
            matches!(&refused, Err(SaveCharacterError::Repo(RepoError::Unstorable { column })) if *column == expected),
            "{expected}: {refused:?}"
        );
    }
    assert_eq!(stored(&repos, &created).await, created);

    // The largest version the column holds is stored.
    let largest = u64::try_from(i64::MAX).unwrap();
    repos
        .characters
        .save_character(moved(&created, 2), largest)
        .await
        .unwrap();
    assert_eq!(stored(&repos, &created).await.save_version, largest);
}

async fn of_concurrent_saves_the_highest_version_stays(repos: Repositories) {
    let owner = account(&repos, "owner").await;
    let created = repos
        .characters
        .create_character(new_character(owner.id, 0, "Contested"))
        .await
        .unwrap();
    // Versions 1 to 16 at once; each writes its version as the column, so the stored row shows which save won.
    let tasks: Vec<_> = (1..=16_u16)
        .map(|version| {
            let (repos, snapshot) = (repos.clone(), moved(&created, version));
            tokio::spawn(async move { repos.characters.save_character(snapshot, u64::from(version)).await })
        })
        .collect();
    for task in tasks {
        match task.await.unwrap() {
            Ok(()) | Err(SaveCharacterError::Stale) => {}
            Err(e) => panic!("unexpected error: {e:?}"),
        }
    }
    let read = stored(&repos, &created).await;
    assert_eq!((read.save_version, read.stats.position.x), (16, 16));
}

/// A new account for [`ReplaceAccount::New`].
async fn new_account(name: &str, role: Role) -> NewAccount {
    let credential = hasher()
        .hash(&ClientPasswordDigest::from_password("password"))
        .await
        .expect("hashing");
    NewAccount {
        login: login(name),
        credential,
        role,
        status: AccountStatus::Active,
    }
}

/// The names of an account's live characters, by slot.
async fn names(repos: &Repositories, account: AccountId) -> Vec<(u8, String)> {
    let list = repos.characters.list_characters(account).await.unwrap();
    list.iter()
        .map(|c| (c.slot.get(), c.name.as_str().to_owned()))
        .collect()
}

/// Council G1 (`fixture.apply`): the account and every character in one step, each saved under the version given.
async fn a_replacement_creates_the_account_and_fills_its_slots(repos: Repositories) {
    let ignored = AccountId::new(999);
    let replaced = repos
        .characters
        .replace_characters(
            ReplaceAccount::New(new_account("Fixed", Role::GameMaster).await),
            vec![new_character(ignored, 0, "Alpha"), new_character(ignored, 3, "Beta")],
            1,
            t0(),
        )
        .await
        .unwrap();
    let account = repos.accounts.find_by_login(&login("Fixed")).await.unwrap().unwrap();
    assert_eq!((replaced.account, account.role), (account.id, Role::GameMaster));
    assert_eq!(
        names(&repos, account.id).await,
        [(0, "Alpha".into()), (3, "Beta".into())]
    );
    // The list carries the worn items; each slot read alone, every item.
    let stored = repos.characters.list_characters(account.id).await.unwrap();
    assert_eq!(stored, worn_only(&replaced.characters));
    assert!(stored.iter().all(|c| c.save_version == 1 && c.account == account.id));
    for character in &replaced.characters {
        assert_eq!(&stored_character(&repos, character).await, character);
    }
}

/// `characters` with their worn items only, as a list shows them.
fn worn_only(characters: &[Character]) -> Vec<Character> {
    characters
        .iter()
        .map(|c| Character {
            items: c.items.iter().filter(|item| item.place.is_worn()).cloned().collect(),
            ..c.clone()
        })
        .collect()
}

/// The listed slots' characters are deleted (soft) and their names are free for the replacements; other slots stay.
async fn a_replacement_deletes_the_listed_slots_and_frees_their_names(repos: Repositories) {
    let owner = account(&repos, "owner").await;
    let old = repos
        .characters
        .create_character(new_character(owner.id, 0, "Alpha"))
        .await
        .unwrap();
    repos
        .characters
        .create_character(new_character(owner.id, 2, "Kept"))
        .await
        .unwrap();
    let replaced = repos
        .characters
        .replace_characters(
            ReplaceAccount::Existing(owner.id),
            // The old slot 0's name, in another case, and a new slot.
            vec![new_character(owner.id, 0, "ALPHA"), new_character(owner.id, 1, "Beta")],
            1,
            t0(),
        )
        .await
        .unwrap();
    assert_ne!(replaced.characters[0].id, old.id);
    assert_eq!(
        names(&repos, owner.id).await,
        [(0, "ALPHA".into()), (1, "Beta".into()), (2, "Kept".into())]
    );
    // The old row is deleted, not overwritten: its save goes nowhere.
    assert!(matches!(
        repos
            .characters
            .save_character(CharacterSnapshot::of_stats(old.id, old.stats.clone()), 5)
            .await,
        Err(SaveCharacterError::UnknownCharacter)
    ));
}

/// Council G1: every refusal leaves the store as it was: no account, no slot emptied, no character half stored.
async fn a_refused_replacement_changes_nothing(repos: Repositories) {
    let owner = account(&repos, "owner").await;
    let other = account(&repos, "other").await;
    repos
        .characters
        .create_character(new_character(owner.id, 0, "Alpha"))
        .await
        .unwrap();
    repos
        .characters
        .create_character(new_character(other.id, 0, "Taken"))
        .await
        .unwrap();
    let before = (names(&repos, owner.id).await, names(&repos, other.id).await);

    // A name another account keeps, after a slot that would have been emptied and refilled.
    let refused = repos
        .characters
        .replace_characters(
            ReplaceAccount::Existing(owner.id),
            vec![new_character(owner.id, 0, "Gamma"), new_character(owner.id, 1, "taken")],
            1,
            t0(),
        )
        .await;
    assert!(matches!(refused, Err(ReplaceCharactersError::NameTaken)), "{refused:?}");
    // One name twice in the fixture, without case; one slot twice.
    let twice = repos
        .characters
        .replace_characters(
            ReplaceAccount::Existing(owner.id),
            vec![new_character(owner.id, 0, "Twin"), new_character(owner.id, 1, "TWIN")],
            1,
            t0(),
        )
        .await;
    assert!(matches!(twice, Err(ReplaceCharactersError::NameTaken)), "{twice:?}");
    let slot_twice = repos
        .characters
        .replace_characters(
            ReplaceAccount::Existing(owner.id),
            vec![new_character(owner.id, 0, "One"), new_character(owner.id, 0, "Two")],
            1,
            t0(),
        )
        .await;
    assert!(
        matches!(slot_twice, Err(ReplaceCharactersError::SlotTwice)),
        "{slot_twice:?}"
    );
    assert_eq!((names(&repos, owner.id).await, names(&repos, other.id).await), before);

    // A new account whose character's name is taken: the account is not created either.
    let refused = repos
        .characters
        .replace_characters(
            ReplaceAccount::New(new_account("Fresh", Role::Player).await),
            vec![new_character(owner.id, 0, "Alpha")],
            1,
            t0(),
        )
        .await;
    assert!(matches!(refused, Err(ReplaceCharactersError::NameTaken)), "{refused:?}");
    assert_eq!(repos.accounts.find_by_login(&login("Fresh")).await.unwrap(), None);
    // A login taken without case; an account that does not exist.
    let taken = repos
        .characters
        .replace_characters(
            ReplaceAccount::New(new_account("OWNER", Role::Player).await),
            Vec::new(),
            1,
            t0(),
        )
        .await;
    assert!(matches!(taken, Err(ReplaceCharactersError::LoginTaken)), "{taken:?}");
    let unknown = repos
        .characters
        .replace_characters(
            ReplaceAccount::Existing(AccountId::new(999)),
            vec![new_character(owner.id, 3, "Nobody")],
            1,
            t0(),
        )
        .await;
    assert!(
        matches!(unknown, Err(ReplaceCharactersError::Repo(RepoError::UnknownAccount))),
        "{unknown:?}"
    );
    assert_eq!((names(&repos, owner.id).await, names(&repos, other.id).await), before);
}

/// Creates a character in `index` of `account` and saves it on `map`.
async fn saved_on(repos: &Repositories, account: AccountId, index: u8, name: &str, map: u16) -> Character {
    let created = repos
        .characters
        .create_character(new_character(account, index, name))
        .await
        .unwrap();
    let mut stats = created.stats.clone();
    stats.position.map = MapId::new(map);
    repos
        .characters
        .save_character(CharacterSnapshot::of_stats(created.id, stats), 1)
        .await
        .unwrap();
    created
}

async fn characters_are_counted_per_map_without_the_deleted(repos: Repositories) {
    let first = account(&repos, "first").await;
    let second = account(&repos, "second").await;
    saved_on(&repos, first.id, 0, "Ten", 10).await;
    saved_on(&repos, second.id, 0, "TenToo", 10).await;
    saved_on(&repos, first.id, 1, "Twenty", 20).await;
    saved_on(&repos, second.id, 1, "Highest", u16::MAX).await;
    let gone = saved_on(&repos, first.id, 2, "Gone", 30).await;
    repos
        .characters
        .delete_character(gone.account, gone.slot, t0())
        .await
        .unwrap();

    let maps = [30, 20, u16::MAX, 10, 20, 99].map(MapId::new);
    assert_eq!(
        repos.characters.count_on_maps(&maps).await.unwrap(),
        [(MapId::new(10), 2), (MapId::new(20), 1), (MapId::new(u16::MAX), 1)],
        "ascending by map, a map listed twice counted once, the deleted and the empty maps left out"
    );
    assert_eq!(repos.characters.count_on_maps(&[]).await.unwrap(), []);
    assert_eq!(
        repos.characters.count_on_maps(&[MapId::new(20)]).await.unwrap(),
        [(MapId::new(20), 1)]
    );
}

/// `account.bans` (D176): every ban of the account, lifted ones with when and why, newest first, at most
/// [`BAN_HISTORY`].
async fn the_ban_history_is_newest_first_with_its_lifts(repos: Repositories) {
    let lena = account(&repos, "lena").await;
    let other = account(&repos, "mira").await;
    assert_eq!(repos.accounts.bans(lena.id).await.unwrap(), Vec::<BanRecord>::new());
    let old = ban(lena.id, t0(), Some(t0().saturating_add(HOUR)), "old");
    let new = ban(lena.id, t0().saturating_add(HOUR * 2), None, "new");
    repos.accounts.add_ban(old.clone()).await.unwrap();
    repos.accounts.add_ban(new.clone()).await.unwrap();
    repos
        .accounts
        .add_ban(ban(other.id, t0(), None, "not hers"))
        .await
        .unwrap();
    let lifted_at = t0().saturating_add(HOUR * 3);
    assert_eq!(repos.accounts.lift_bans(lena.id, "appeal", lifted_at).await.unwrap(), 1);
    assert_eq!(
        repos.accounts.bans(lena.id).await.unwrap(),
        [
            BanRecord {
                ban: new,
                lifted: Some((lifted_at, "appeal".to_owned()))
            },
            BanRecord { ban: old, lifted: None },
        ]
    );
    // At most the newest BAN_HISTORY; two with one start: the later added first.
    for n in 0..BAN_HISTORY {
        let start = t0().saturating_add(HOUR * (10 + u32::try_from(n / 2).unwrap()));
        repos
            .accounts
            .add_ban(ban(other.id, start, None, &format!("ban {n}")))
            .await
            .unwrap();
    }
    let history = repos.accounts.bans(other.id).await.unwrap();
    assert_eq!(history.len(), BAN_HISTORY);
    assert_eq!(history[0].ban.reason, format!("ban {}", BAN_HISTORY - 1));
    assert_eq!(history[1].ban.reason, format!("ban {}", BAN_HISTORY - 2));
    assert!(history.iter().all(|record| record.ban.reason != "not hers"));
}

/// `account.role` (D176): the role is stored; an account that does not exist is refused.
async fn a_role_is_set_on_an_existing_account(repos: Repositories) {
    let nina = account(&repos, "nina").await;
    repos.accounts.set_role(nina.id, Role::GameMaster).await.unwrap();
    assert_eq!(
        repos.accounts.find_by_id(nina.id).await.unwrap().unwrap().role,
        Role::GameMaster
    );
    assert!(matches!(
        repos.accounts.set_role(AccountId::new(9_999), Role::Player).await,
        Err(RepoError::UnknownAccount)
    ));
}

/// `account.ban <player>` (D176): the live character named so, without case, gives its account and role; a deleted one
/// gives nothing.
async fn a_character_names_its_account(repos: Repositories) {
    let olga = account(&repos, "olga").await;
    let created = repos
        .characters
        .create_character(new_character(olga.id, 0, "Olgaria"))
        .await
        .unwrap();
    assert_eq!(
        repos.accounts.account_of_character("OLGARIA").await.unwrap(),
        Some(CharacterAccount {
            account: olga.id,
            role: Role::Player,
            character: created.id,
            name: "Olgaria".to_owned(),
        })
    );
    assert_eq!(repos.accounts.account_of_character("Nobody").await.unwrap(), None);
    repos.characters.delete_character(olga.id, slot(0), t0()).await.unwrap();
    assert_eq!(repos.accounts.account_of_character("Olgaria").await.unwrap(), None);
}
