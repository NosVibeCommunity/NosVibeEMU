//! Families (migration 0008, D163, D164): founding with the founder's gold in one transaction, an upgrade bought with
//! the head's gold and the family's version checked, the warehouse as escrow (`sent` to the family, `received` back,
//! the realm audit pairing both with the warehouse rows), the write-behind rows, and the realm's load. Every backend
//! gives these results.

use crate::support::{both_backends, hasher};
use ids::{CharacterId, CharacterSlot, FamilyId, Gender, HairColor, HairStyle, ItemInstanceId, ItemVnum, Pocket};
use persistence::{
    AccountStatus, Character, CharacterName, CharacterSnapshot, ClientPasswordDigest, FamilyWriteRow, ItemEventKind,
    ItemPlace, ItemValues, LoginName, NewAccount, NewCharacter, NewItem, NewItemEvent, RealmMismatch, RealmWrite,
    RepoError, Repositories, Role, SaveCharacterError, StartingValues, StoredFamily, StoredFamilyLog,
    StoredFamilyMember, StoredFamilyRights, StoredItem, StoredStashItem, StoredStashLog, Timestamp, audit, audit_realm,
};

both_backends!(
    founding_writes_the_family_with_the_founders_save,
    a_name_is_taken_without_case_and_a_character_is_in_one_family,
    an_upgrade_checks_and_raises_the_version,
    the_warehouse_holds_an_item_in_escrow_and_gives_it_back,
    a_stack_changed_in_place_keeps_its_slot_and_number,
    the_write_behind_rows_and_the_load,
    ranks_change_together_and_a_family_has_one_head,
);

/// Review R1-3: a hand-over's two rows are one write: both land, or neither does; the store never holds two heads.
async fn ranks_change_together_and_a_family_has_one_head(repos: Repositories) {
    let (a, b) = (created(&repos, "Head").await, created(&repos, "Deputy").await);
    save_with(
        &repos,
        &a,
        1,
        0,
        FamilyWriteRow::Create(family(1, "Hearth", vec![member(a.id, 0), member(b.id, 1)])),
    )
    .await
    .unwrap();
    let write = |w| async { repos.realm.apply_realm(RealmWrite::Family(w)).await };
    let members = |rows: Vec<StoredFamilyMember>| FamilyWriteRow::Members {
        family: FamilyId::new(1),
        members: rows,
    };
    let heads = || async {
        let loaded = loaded_family(&repos, 1).await.unwrap();
        loaded
            .family
            .members
            .iter()
            .map(|m| (m.character, m.authority))
            .collect::<Vec<_>>()
    };
    // The new head first: two heads after its row, refused whole.
    assert!(write(members(vec![member(b.id, 0), member(a.id, 1)])).await.is_err());
    assert_eq!(heads().await, vec![(a.id, 0), (b.id, 1)]);
    // A second head alone, refused.
    assert!(
        write(FamilyWriteRow::Member {
            family: FamilyId::new(1),
            character: b.id,
            member: Some(member(b.id, 0)),
        })
        .await
        .is_err()
    );
    // A row that fails after the hand-over's (an unknown character): nothing of the write lands.
    let unknown = member(CharacterId::new(999_999), 3);
    assert!(
        write(members(vec![member(a.id, 1), member(b.id, 0), unknown]))
            .await
            .is_err()
    );
    assert_eq!(heads().await, vec![(a.id, 0), (b.id, 1)]);
    // The old head first: both land.
    write(members(vec![member(a.id, 1), member(b.id, 0)])).await.unwrap();
    assert_eq!(heads().await, vec![(a.id, 1), (b.id, 0)]);
}

fn t0() -> Timestamp {
    Timestamp::from_unix_micros(1_764_720_000_000_000)
}

/// A character named `name` on an account of its own, holding one stack of 10 in its etc pocket.
async fn created(repos: &Repositories, name: &str) -> Character {
    let credential = hasher()
        .hash(&ClientPasswordDigest::from_password("password"))
        .await
        .unwrap();
    let owner = repos
        .accounts
        .create_account(NewAccount {
            login: LoginName::new(name).unwrap(),
            credential,
            role: Role::Player,
            status: AccountStatus::Active,
        })
        .await
        .unwrap();
    let starting = StartingValues {
        items: vec![NewItem {
            place: ItemPlace::Pocket(Pocket::Etc, 0),
            values: ItemValues::new(ItemVnum::new(2024), 10),
        }],
        ..StartingValues::adventurer()
    };
    repos
        .characters
        .create_character(NewCharacter::new(
            owner.id,
            CharacterSlot::new(0),
            CharacterName::new(name).unwrap(),
            (Gender::Male, HairStyle::A, HairColor::new(0)),
            &starting,
        ))
        .await
        .unwrap()
}

fn rights() -> StoredFamilyRights {
    StoredFamilyRights {
        keeper_invite: true,
        keeper_notice: true,
        keeper_shout: true,
        keeper_history: true,
        keeper_warehouse: 1,
        member_history: true,
        member_warehouse: 0,
    }
}

fn member(character: CharacterId, authority: i16) -> StoredFamilyMember {
    StoredFamilyMember {
        character,
        authority,
        title: 0,
        daily_message: String::new(),
        daily_message_day: 0,
        experience: 0,
        joined_at: t0(),
        last_online_at: t0(),
        name: String::new(),
        level: 0,
        hero_level: 0,
        class: 0,
        gender: 0,
    }
}

fn family(id: u64, name: &str, members: Vec<StoredFamilyMember>) -> StoredFamily {
    StoredFamily {
        id: FamilyId::new(id),
        name: name.to_owned(),
        level: 1,
        experience: 0,
        faction: 1,
        head_gender: 0,
        notice: String::new(),
        rights: rights(),
        version: 1,
        upgrades: Vec::new(),
        members,
    }
}

/// `character` with `gold`, saved at `version` with `write`.
async fn save_with(
    repos: &Repositories,
    character: &Character,
    version: u64,
    gold: u64,
    write: FamilyWriteRow,
) -> Result<(), SaveCharacterError> {
    let mut stats = character.stats.clone();
    stats.gold = gold;
    repos
        .characters
        .save_character_with(
            CharacterSnapshot::of_stats(character.id, stats),
            version,
            RealmWrite::Family(write),
        )
        .await
}

async fn loaded_family(repos: &Repositories, id: u64) -> Option<persistence::LoadedFamilyRow> {
    repos
        .realm
        .families()
        .await
        .unwrap()
        .families
        .into_iter()
        .find(|f| f.family.id == FamilyId::new(id))
}

/// The founder pays with its save and the three rows land with it; a stale save writes no family.
async fn founding_writes_the_family_with_the_founders_save(repos: Repositories) {
    let (a, b, c) = (
        created(&repos, "Head").await,
        created(&repos, "Deputy").await,
        created(&repos, "Second").await,
    );
    let members = vec![member(a.id, 0), member(b.id, 1), member(c.id, 1)];
    save_with(
        &repos,
        &a,
        1,
        0,
        FamilyWriteRow::Create(family(1, "Hearth", members.clone())),
    )
    .await
    .unwrap();
    let loaded = loaded_family(&repos, 1).await.unwrap();
    assert_eq!(loaded.family.name, "Hearth");
    assert_eq!(loaded.family.members.len(), 3);
    assert_eq!(loaded.family.members[0].name, "Head");
    assert_eq!(repos.realm.families().await.unwrap().next_id, 2);
    // Stale: nothing of family 2.
    let error = save_with(&repos, &a, 1, 0, FamilyWriteRow::Create(family(2, "Other", Vec::new())))
        .await
        .unwrap_err();
    assert!(matches!(error, SaveCharacterError::Stale), "{error:?}");
    assert!(loaded_family(&repos, 2).await.is_none());
}

/// A second family of the same name without case is refused, as is a member already in a family: neither the
/// family nor the save is written.
async fn a_name_is_taken_without_case_and_a_character_is_in_one_family(repos: Repositories) {
    let (a, b) = (created(&repos, "Head").await, created(&repos, "Other").await);
    save_with(
        &repos,
        &a,
        1,
        0,
        FamilyWriteRow::Create(family(1, "Hearth", vec![member(a.id, 0)])),
    )
    .await
    .unwrap();
    let error = save_with(
        &repos,
        &b,
        1,
        5,
        FamilyWriteRow::Create(family(2, "HEARTH", vec![member(b.id, 0)])),
    )
    .await
    .unwrap_err();
    assert!(
        matches!(error, SaveCharacterError::Repo(RepoError::Unstorable { .. })),
        "{error:?}"
    );
    let error = save_with(
        &repos,
        &b,
        1,
        5,
        FamilyWriteRow::Create(family(2, "Fire", vec![member(a.id, 0)])),
    )
    .await
    .unwrap_err();
    assert!(
        matches!(error, SaveCharacterError::Repo(RepoError::Unstorable { .. })),
        "{error:?}"
    );
    assert!(loaded_family(&repos, 2).await.is_none());
    // A disbanded family's name is free again.
    repos
        .realm
        .apply_realm(RealmWrite::Family(FamilyWriteRow::Disband {
            family: FamilyId::new(1),
            at: t0(),
        }))
        .await
        .unwrap();
    save_with(
        &repos,
        &b,
        1,
        5,
        FamilyWriteRow::Create(family(2, "hearth", vec![member(b.id, 0)])),
    )
    .await
    .unwrap();
    let loaded = repos.realm.families().await.unwrap();
    assert_eq!(loaded.families.len(), 1);
    assert_eq!(loaded.next_id, 3);
}

/// An upgrade expects the family's version and raises it: a second write expecting the old one writes nothing.
async fn an_upgrade_checks_and_raises_the_version(repos: Repositories) {
    let a = created(&repos, "Head").await;
    save_with(
        &repos,
        &a,
        1,
        0,
        FamilyWriteRow::Create(family(1, "Hearth", vec![member(a.id, 0)])),
    )
    .await
    .unwrap();
    let upgrade = |vnum| FamilyWriteRow::Upgrade {
        family: FamilyId::new(1),
        version: 1,
        vnum,
    };
    save_with(&repos, &a, 2, 0, upgrade(1280)).await.unwrap();
    let error = save_with(&repos, &a, 3, 0, upgrade(1282)).await.unwrap_err();
    assert!(
        matches!(error, SaveCharacterError::Repo(RepoError::Unstorable { .. })),
        "{error:?}"
    );
    let loaded = loaded_family(&repos, 1).await.unwrap();
    assert_eq!(
        (loaded.family.upgrades.as_slice(), loaded.family.version),
        (&[1280][..], 2)
    );
}

fn transfer(key: u64, item: ItemInstanceId, received: bool, reference: u64) -> NewItemEvent {
    NewItemEvent {
        key: (key, 0),
        at: t0(),
        kind: if received {
            ItemEventKind::Received
        } else {
            ItemEventKind::Sent
        },
        item: Some(item),
        vnum: ItemVnum::new(2024),
        amount: 10,
        source: "family warehouse".to_owned(),
        detail: Some(if received {
            format!(r#"{{"from":"family","ref":{reference},"rarity":0,"upgrade":0}}"#)
        } else {
            format!(r#"{{"to":"family","ref":{reference}}}"#)
        }),
    }
}

/// A deposit moves the item into the warehouse with its number (`sent` to the family), the realm audit pairs it with
/// the escrow row; a withdrawal moves it back (`received`), both audits stay clean.
async fn the_warehouse_holds_an_item_in_escrow_and_gives_it_back(repos: Repositories) {
    let a = created(&repos, "Head").await;
    save_with(
        &repos,
        &a,
        1,
        0,
        FamilyWriteRow::Create(family(1, "Hearth", vec![member(a.id, 0)])),
    )
    .await
    .unwrap();
    let item = a.items[0].clone();
    // The place is not stored (the slot is): a warehouse item reads at the main pocket's first slot.
    let stash = |id: ItemInstanceId| StoredStashItem {
        slot: 2,
        item: StoredItem {
            id,
            place: ItemPlace::Pocket(Pocket::Main, 0),
            ..item.clone()
        },
        stacks: true,
        reference: 77,
    };
    let deposit = FamilyWriteRow::Stash {
        family: FamilyId::new(1),
        version: 1,
        slots: vec![(2, Some(stash(item.id)))],
        log: Some(StoredStashLog {
            withdraw: false,
            actor: "Head".to_owned(),
            vnum: 2024,
            amount: 10,
            at: t0(),
        }),
        max_logs: 1,
    };
    repos
        .characters
        .save_character_with(
            CharacterSnapshot {
                items: Some(Vec::new()),
                events: vec![transfer(2, item.id, false, 77)],
                ..CharacterSnapshot::of_stats(a.id, a.stats.clone())
            },
            2,
            RealmWrite::Family(deposit),
        )
        .await
        .unwrap();
    let loaded = loaded_family(&repos, 1).await.unwrap();
    assert_eq!(loaded.stash, vec![stash(item.id)]);
    assert_eq!(loaded.stash_logs.len(), 1);
    // Review R1-20: an item in a warehouse counts against removing its definition.
    assert_eq!(
        repos.items.count_by_vnum(&[ItemVnum::new(2024)]).await.unwrap(),
        vec![(ItemVnum::new(2024), 1)]
    );
    let realm = audit_realm(&repos.items.audit_realm().await.unwrap());
    assert!(realm.is_clean() && realm.escrowed == 1, "{}", realm.to_json());
    // The item in both places at once is a duplicate the audit sees (the store does not refuse it: two tables).
    repos
        .characters
        .save_character(
            CharacterSnapshot {
                items: Some(vec![item.clone()]),
                ..CharacterSnapshot::of_stats(a.id, a.stats.clone())
            },
            3,
        )
        .await
        .unwrap();
    let realm = audit_realm(&repos.items.audit_realm().await.unwrap());
    assert!(
        matches!(realm.mismatch, Some(RealmMismatch::StoredAndEscrowed { .. })),
        "{}",
        realm.to_json()
    );
    // Withdrawn: back with its number, the slot empty.
    let withdraw = FamilyWriteRow::Stash {
        family: FamilyId::new(1),
        version: 2,
        slots: vec![(2, None)],
        log: Some(StoredStashLog {
            withdraw: true,
            actor: "Head".to_owned(),
            vnum: 2024,
            amount: 10,
            at: t0(),
        }),
        max_logs: 1,
    };
    repos
        .characters
        .save_character_with(
            CharacterSnapshot {
                items: Some(vec![item.clone()]),
                events: vec![transfer(4, item.id, true, 77)],
                ..CharacterSnapshot::of_stats(a.id, a.stats.clone())
            },
            4,
            RealmWrite::Family(withdraw),
        )
        .await
        .unwrap();
    let loaded = loaded_family(&repos, 1).await.unwrap();
    assert!(loaded.stash.is_empty());
    // The newest one entry kept.
    assert_eq!(loaded.stash_logs.len(), 1);
    assert!(loaded.stash_logs[0].withdraw);
    let report = audit(&repos.items.audit("Head").await.unwrap().unwrap());
    assert!(report.is_clean(), "{}", report.to_json());
    let realm = audit_realm(&repos.items.audit_realm().await.unwrap());
    assert!(realm.is_clean() && realm.escrowed == 0, "{}", realm.to_json());
}

/// The write-behind's rows: a member joins, its rank and quote change, a history entry (the newest kept), the
/// family's row; the load reads them with the member's name now.
async fn the_write_behind_rows_and_the_load(repos: Repositories) {
    let (a, b) = (created(&repos, "Head").await, created(&repos, "Joiner").await);
    save_with(
        &repos,
        &a,
        1,
        0,
        FamilyWriteRow::Create(family(1, "Hearth", vec![member(a.id, 0)])),
    )
    .await
    .unwrap();
    let write = |w| async { repos.realm.apply_realm(RealmWrite::Family(w)).await };
    let mut joined = member(b.id, 3);
    joined.daily_message = "hi there".to_owned();
    joined.daily_message_day = 20_000;
    write(FamilyWriteRow::Member {
        family: FamilyId::new(1),
        character: b.id,
        member: Some(joined),
    })
    .await
    .unwrap();
    for n in 0..3 {
        write(FamilyWriteRow::Log {
            family: FamilyId::new(1),
            log: StoredFamilyLog {
                kind: 11,
                actor: format!("actor{n}"),
                args: ["a".to_owned(), String::new(), String::new()],
                at: t0(),
            },
            max_logs: 2,
        })
        .await
        .unwrap();
    }
    write(FamilyWriteRow::Family {
        family: FamilyId::new(1),
        level: 3,
        experience: 250,
        faction: 2,
        head_gender: 1,
        notice: "Welcome".to_owned(),
        rights: StoredFamilyRights {
            member_warehouse: 2,
            ..rights()
        },
    })
    .await
    .unwrap();
    let loaded = loaded_family(&repos, 1).await.unwrap();
    assert_eq!(
        (
            loaded.family.level,
            loaded.family.experience,
            loaded.family.notice.as_str()
        ),
        (3, 250, "Welcome")
    );
    assert_eq!(loaded.family.rights.member_warehouse, 2);
    let joiner = loaded.family.members.iter().find(|m| m.character == b.id).unwrap();
    assert_eq!((joiner.name.as_str(), joiner.authority), ("Joiner", 3));
    assert_eq!(joiner.daily_message, "hi there");
    // The oldest entry trimmed, in order.
    let actors: Vec<&str> = loaded.logs.iter().map(|l| l.actor.as_str()).collect();
    assert_eq!(actors, ["actor1", "actor2"]);
    // A member in another family is refused.
    let error = write(FamilyWriteRow::Create(family(9, "Other", vec![member(b.id, 0)])))
        .await
        .unwrap_err();
    assert!(matches!(error, RepoError::Unstorable { .. }), "{error:?}");
    // The member leaves; the family disbands: not loaded any more.
    write(FamilyWriteRow::Member {
        family: FamilyId::new(1),
        character: b.id,
        member: None,
    })
    .await
    .unwrap();
    assert_eq!(loaded_family(&repos, 1).await.unwrap().family.members.len(), 1);
    write(FamilyWriteRow::Disband {
        family: FamilyId::new(1),
        at: t0(),
    })
    .await
    .unwrap();
    assert!(loaded_family(&repos, 1).await.is_none());
}

/// A stack the warehouse keeps in its slot with another amount (a merge, a part withdrawn): the slot rewritten with
/// the same item number, the version raised each time.
async fn a_stack_changed_in_place_keeps_its_slot_and_number(repos: Repositories) {
    let a = created(&repos, "Head").await;
    save_with(
        &repos,
        &a,
        1,
        0,
        FamilyWriteRow::Create(family(1, "Hearth", vec![member(a.id, 0)])),
    )
    .await
    .unwrap();
    let item = a.items[0].clone();
    let stash = |amount: u16| StoredStashItem {
        slot: 0,
        item: StoredItem {
            place: ItemPlace::Pocket(Pocket::Main, 0),
            values: persistence::ItemValues {
                amount,
                ..item.values.clone()
            },
            ..item.clone()
        },
        stacks: true,
        reference: 77,
    };
    let write = |version: u64, amount: u16| FamilyWriteRow::Stash {
        family: FamilyId::new(1),
        version,
        slots: vec![(0, Some(stash(amount)))],
        log: None,
        max_logs: 10,
    };
    for (version, amount) in [(1, 4), (2, 10), (3, 7)] {
        repos
            .characters
            .save_character_with(
                CharacterSnapshot {
                    items: Some(Vec::new()),
                    ..CharacterSnapshot::of_stats(a.id, a.stats.clone())
                },
                version + 1,
                RealmWrite::Family(write(version, amount)),
            )
            .await
            .unwrap_or_else(|e| panic!("version {version}: {e}"));
    }
    let loaded = loaded_family(&repos, 1).await.unwrap();
    assert_eq!(loaded.stash, vec![stash(7)]);
}
