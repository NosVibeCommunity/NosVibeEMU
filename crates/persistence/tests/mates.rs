//! The companion suite (`docs/spec/companions/entities.md` §6, migration 0005): every backend gives these results.

use crate::support::{both_backends, hasher};
use ids::PartnerPart;
use ids::{AccountId, CharacterSlot, Gender, HairColor, HairStyle, ItemInstanceId, ItemVnum, MonsterVnum};
use persistence::{
    Account, AccountStatus, Character, CharacterName, CharacterSnapshot, ClientPasswordDigest, ItemPlace, ItemValues,
    LoginName, MateKind, NewAccount, NewCharacter, RepoError, Repositories, Role, SaveCharacterError, StartingValues,
    StoredItem, StoredMate,
};

both_backends!(
    a_new_character_has_no_companion,
    a_save_writes_every_companion_and_the_partners_equipment,
    a_save_replaces_the_companions_and_swaps_the_team_in_one_save,
    a_save_without_companions_leaves_the_rows,
    a_stale_save_writes_no_companion,
    companions_out_of_the_rules_are_refused_and_nothing_is_written,
);

async fn created(repos: &Repositories, name: &str) -> Character {
    let credential = hasher()
        .hash(&ClientPasswordDigest::from_password("password"))
        .await
        .expect("hashing");
    let owner: Account = repos
        .accounts
        .create_account(NewAccount {
            login: LoginName::new(name).unwrap(),
            credential,
            role: Role::Player,
            status: AccountStatus::Active,
        })
        .await
        .expect("creating an account");
    let new = NewCharacter::new(
        owner.id,
        CharacterSlot::new(0),
        CharacterName::new(name).unwrap(),
        (Gender::Male, HairStyle::A, HairColor::new(0)),
        &StartingValues::adventurer(),
    );
    repos.characters.create_character(new).await.unwrap()
}

async fn read(repos: &Repositories, account: AccountId) -> Character {
    repos
        .characters
        .character_in_slot(account, CharacterSlot::new(0))
        .await
        .unwrap()
        .expect("stored")
}

fn mate(kind: MateKind, slot: u8, in_team: bool) -> StoredMate {
    StoredMate {
        kind,
        slot,
        vnum: MonsterVnum::new(317 + u32::from(slot)),
        level: 42,
        xp: 1_234_567,
        loyalty: 1000,
        hp: 4_000_000_000,
        mp: 77,
        name: Some("Ber^ry ö".to_owned()),
        in_team,
        skin: 2105,
    }
}

/// A full team (a partner and a pet), a partner in the kennel and three pets, as the world sends them.
fn full() -> Vec<StoredMate> {
    vec![
        mate(MateKind::Partner, 0, true),
        mate(MateKind::Partner, 31, false),
        mate(MateKind::Pet, 0, false),
        StoredMate {
            name: None,
            xp: i64::MAX as u64,
            ..mate(MateKind::Pet, 1, true)
        },
        mate(MateKind::Pet, 89, false),
    ]
}

fn with_mates(character: &Character, mates: Vec<StoredMate>) -> CharacterSnapshot {
    CharacterSnapshot {
        mates: Some(mates),
        ..CharacterSnapshot::of_stats(character.id, character.stats.clone())
    }
}

async fn a_new_character_has_no_companion(repos: Repositories) {
    let hero = created(&repos, "Hero").await;
    assert!(hero.mates.is_empty());
    assert!(read(&repos, hero.account).await.mates.is_empty());
}

/// Every value of every companion reads back as written, by kind then slot; a partner's equipment is stored in its
/// places (`200 + slot × 8 + part`) and read back there.
async fn a_save_writes_every_companion_and_the_partners_equipment(repos: Repositories) {
    let hero = created(&repos, "Hero").await;
    let numbers = repos.items.reserve_item_ids(2).await.unwrap();
    let first = numbers[0].first;
    let gear = |offset: u64, place| StoredItem {
        id: ItemInstanceId::new(first.get() + offset),
        place,
        values: ItemValues::new(ItemVnum::new(990), 1),
    };
    let mut items = hero.items.clone();
    items.push(gear(
        0,
        ItemPlace::Partner {
            mate: 0,
            part: PartnerPart::Weapon,
        },
    ));
    items.push(gear(
        1,
        ItemPlace::Partner {
            mate: 31,
            part: PartnerPart::Specialist,
        },
    ));
    let mut snapshot = with_mates(&hero, full());
    snapshot.items = Some(items);
    repos.characters.save_character(snapshot, 1).await.unwrap();

    let stored = read(&repos, hero.account).await;
    assert_eq!(stored.mates, full());
    let partner_places: Vec<_> = stored
        .items
        .iter()
        .filter(|item| matches!(item.place, ItemPlace::Partner { .. }))
        .map(|item| item.place)
        .collect();
    assert_eq!(
        partner_places,
        [
            ItemPlace::Partner {
                mate: 0,
                part: PartnerPart::Weapon
            },
            ItemPlace::Partner {
                mate: 31,
                part: PartnerPart::Specialist
            },
        ]
    );
    assert_eq!(stored.items.len(), hero.items.len() + 2);
}

/// A later save's list is the list: a companion not in it is gone, and moving the team mark from one pet to another
/// is one save (the database never holds two pets in the team, nor none in between).
async fn a_save_replaces_the_companions_and_swaps_the_team_in_one_save(repos: Repositories) {
    let hero = created(&repos, "Hero").await;
    repos
        .characters
        .save_character(with_mates(&hero, full()), 1)
        .await
        .unwrap();
    let swapped = vec![
        mate(MateKind::Partner, 0, true),
        mate(MateKind::Pet, 0, true),
        mate(MateKind::Pet, 1, false),
    ];
    repos
        .characters
        .save_character(with_mates(&hero, swapped.clone()), 2)
        .await
        .unwrap();
    assert_eq!(read(&repos, hero.account).await.mates, swapped);
    repos
        .characters
        .save_character(with_mates(&hero, Vec::new()), 3)
        .await
        .unwrap();
    assert!(read(&repos, hero.account).await.mates.is_empty());
}

async fn a_save_without_companions_leaves_the_rows(repos: Repositories) {
    let hero = created(&repos, "Hero").await;
    repos
        .characters
        .save_character(with_mates(&hero, full()), 1)
        .await
        .unwrap();
    repos
        .characters
        .save_character(CharacterSnapshot::of_stats(hero.id, hero.stats.clone()), 2)
        .await
        .unwrap();
    assert_eq!(read(&repos, hero.account).await.mates, full());
}

/// The save version rule holds for the companions too: a save at or below the stored version writes none of them.
async fn a_stale_save_writes_no_companion(repos: Repositories) {
    let hero = created(&repos, "Hero").await;
    repos
        .characters
        .save_character(with_mates(&hero, full()), 5)
        .await
        .unwrap();
    for version in [5, 4] {
        let stale = repos
            .characters
            .save_character(with_mates(&hero, vec![mate(MateKind::Pet, 3, false)]), version)
            .await;
        assert!(matches!(stale, Err(SaveCharacterError::Stale)), "{stale:?}");
    }
    assert_eq!(read(&repos, hero.account).await.mates, full());
}

/// Two of a kind in the team, a slot twice or beyond its kind's, level 0, a name too long or empty: the save is
/// refused naming the column, and nothing of it is written.
async fn companions_out_of_the_rules_are_refused_and_nothing_is_written(repos: Repositories) {
    let hero = created(&repos, "Hero").await;
    repos
        .characters
        .save_character(with_mates(&hero, full()), 1)
        .await
        .unwrap();
    let cases = [
        (
            vec![mate(MateKind::Pet, 0, true), mate(MateKind::Pet, 1, true)],
            "mates.in_team",
        ),
        (
            vec![mate(MateKind::Pet, 0, false), mate(MateKind::Pet, 0, false)],
            "mates.slot",
        ),
        (vec![mate(MateKind::Pet, 90, false)], "mates.slot"),
        (vec![mate(MateKind::Partner, 32, false)], "mates.slot"),
        (
            vec![StoredMate {
                level: 0,
                ..mate(MateKind::Pet, 0, false)
            }],
            "mates.level",
        ),
        (
            vec![StoredMate {
                name: Some("x".repeat(31)),
                ..mate(MateKind::Pet, 0, false)
            }],
            "mates.name",
        ),
        (
            vec![StoredMate {
                name: Some(String::new()),
                ..mate(MateKind::Pet, 0, false)
            }],
            "mates.name",
        ),
        (
            vec![StoredMate {
                xp: u64::MAX,
                ..mate(MateKind::Pet, 0, false)
            }],
            "mates.xp",
        ),
    ];
    for (version, (mates, column)) in (2..).zip(cases) {
        let mut snapshot = with_mates(&hero, mates);
        snapshot.stats.gold = 99;
        let refused = repos.characters.save_character(snapshot, version).await;
        assert!(
            matches!(&refused, Err(SaveCharacterError::Repo(RepoError::Unstorable { column: c })) if *c == column),
            "{column}: {refused:?}"
        );
    }
    let stored = read(&repos, hero.account).await;
    assert_eq!((stored.mates, stored.stats.gold), (full(), hero.stats.gold));
}
