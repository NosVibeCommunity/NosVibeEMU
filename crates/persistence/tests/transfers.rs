//! Multi-entity durability (D156) and the realm audit (D155): a joint save of two characters, a save with realm rows,
//! the realm's own rows, and the audit of every transfer. Every backend gives these results.

use crate::support::{both_backends, hasher};
use ids::{CharacterId, CharacterSlot, Gender, HairColor, HairStyle, ItemInstanceId, ItemVnum, Pocket};
use persistence::{
    AccountStatus, Character, CharacterName, CharacterSnapshot, ClientPasswordDigest, ItemEventKind, ItemPlace,
    ItemValues, LoginName, NewAccount, NewCharacter, NewItem, NewItemEvent, RealmMismatch, RealmWrite, RelationRow,
    RepoError, Repositories, Role, SaveCharacterError, SaveJointError, StartingValues, Timestamp, audit, audit_realm,
};

both_backends!(
    a_joint_save_moves_an_item_with_its_number,
    a_stale_part_writes_neither,
    an_unstorable_part_writes_neither,
    a_joint_save_of_one_character_twice_is_refused,
    two_joint_saves_of_one_pair_in_both_orders_both_land,
    a_save_with_realm_rows_writes_both_or_neither,
    the_realm_writes_its_rows_alone,
    a_friendship_is_written_whole_and_read_with_live_names,
);

fn t0() -> Timestamp {
    Timestamp::from_unix_micros(1_764_720_000_000_000)
}

/// A character named `name` on an account of its own, holding one item in its etc pocket.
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

fn transfer(key: u64, item: ItemInstanceId, received: bool, to_from: CharacterId, reference: u64) -> NewItemEvent {
    let detail = if received {
        format!(
            r#"{{"from":{},"ref":{reference},"rarity":0,"upgrade":0}}"#,
            to_from.get()
        )
    } else {
        format!(r#"{{"to":{},"ref":{reference}}}"#, to_from.get())
    };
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
        source: "trade 1".to_owned(),
        detail: Some(detail),
    }
}

/// `a` gives its item to `b` (to `b`'s etc slot 1), both saved at `version`, the transfer logged under `reference`.
fn gives(a: &Character, b: &Character, version: u64, reference: u64) -> [(CharacterSnapshot, u64); 2] {
    let item = a.items[0].clone();
    let mut theirs = b.items.clone();
    theirs.push(persistence::StoredItem {
        place: ItemPlace::Pocket(Pocket::Etc, 1),
        ..item.clone()
    });
    [
        (
            CharacterSnapshot {
                items: Some(Vec::new()),
                events: vec![transfer(version, item.id, false, b.id, reference)],
                ..CharacterSnapshot::of_stats(a.id, a.stats.clone())
            },
            version,
        ),
        (
            CharacterSnapshot {
                items: Some(theirs),
                events: vec![transfer(version, item.id, true, a.id, reference)],
                ..CharacterSnapshot::of_stats(b.id, b.stats.clone())
            },
            version,
        ),
    ]
}

async fn stored(repos: &Repositories, name: &str) -> Character {
    let account = repos
        .accounts
        .find_by_login(&LoginName::new(name).unwrap())
        .await
        .unwrap()
        .unwrap();
    repos
        .characters
        .character_in_slot(account.id, CharacterSlot::new(0))
        .await
        .unwrap()
        .unwrap()
}

async fn clean(repos: &Repositories, names: &[&str]) {
    for name in names {
        let report = audit(&repos.items.audit(name).await.unwrap().unwrap());
        assert!(report.is_clean(), "{name}: {}", report.to_json());
    }
    let realm = audit_realm(&repos.items.audit_realm().await.unwrap());
    assert!(realm.is_clean(), "{}", realm.to_json());
}

/// The item one gives keeps its number with the other (every delete before any write), both audits are clean, and
/// it can come back the same way (A → B → A).
async fn a_joint_save_moves_an_item_with_its_number(repos: Repositories) {
    let (a, b) = (created(&repos, "Giver").await, created(&repos, "Taker").await);
    let item = a.items[0].id;
    repos.characters.save_characters(gives(&a, &b, 1, 7)).await.unwrap();
    let (a1, b1) = (stored(&repos, "Giver").await, stored(&repos, "Taker").await);
    assert!(a1.items.is_empty());
    assert_eq!(
        b1.items.iter().map(|i| i.id).collect::<Vec<_>>(),
        vec![b.items[0].id, item]
    );
    assert_eq!((a1.save_version, b1.save_version), (1, 1));
    clean(&repos, &["Giver", "Taker"]).await;
    // Back again, the parts in the other order.
    let mut back = gives(&b1, &a1, 2, 8);
    // `b1` gives its first item (its own); give the traded one instead.
    let traded = b1.items.iter().find(|i| i.id == item).unwrap().clone();
    back[0].0.items = Some(vec![b1.items[0].clone()]);
    back[0].0.events = vec![transfer(2, item, false, a.id, 8)];
    back[1].0.items = Some(vec![persistence::StoredItem {
        place: ItemPlace::Pocket(Pocket::Etc, 0),
        ..traded
    }]);
    back[1].0.events = vec![transfer(2, item, true, b.id, 8)];
    repos.characters.save_characters(back).await.unwrap();
    assert_eq!(
        stored(&repos, "Giver").await.items[0].id,
        item,
        "home again with its number"
    );
    clean(&repos, &["Giver", "Taker"]).await;
}

/// A part whose stored version is the same or newer refuses the whole joint save: nothing of either is written.
async fn a_stale_part_writes_neither(repos: Repositories) {
    let (a, b) = (created(&repos, "Giver").await, created(&repos, "Taker").await);
    let only_b = CharacterSnapshot::of_stats(b.id, b.stats.clone());
    repos.characters.save_character(only_b, 5).await.unwrap();
    let error = repos.characters.save_characters(gives(&a, &b, 3, 7)).await.unwrap_err();
    assert!(matches!(error, SaveJointError::Stale(1)), "{error:?}");
    let a1 = stored(&repos, "Giver").await;
    assert_eq!((a1.items.len(), a1.save_version), (1, 0), "the giver kept its item");
    assert_eq!(stored(&repos, "Taker").await.items.len(), 1);
    clean(&repos, &["Giver", "Taker"]).await;
}

/// A part that does not fit its columns (an event's detail that is no JSON object) refuses the whole joint save, after
/// the other part's rows were written in the same transaction: none of it stays.
async fn an_unstorable_part_writes_neither(repos: Repositories) {
    let (a, b) = (created(&repos, "Giver").await, created(&repos, "Taker").await);
    let mut parts = gives(&a, &b, 1, 7);
    parts[1].0.events[0].detail = Some("[1]".to_owned());
    let error = repos.characters.save_characters(parts).await.unwrap_err();
    assert!(
        matches!(error, SaveJointError::Repo(RepoError::Unstorable { .. })),
        "{error:?}"
    );
    assert_eq!(stored(&repos, "Giver").await.items.len(), 1);
    assert_eq!(stored(&repos, "Taker").await.items.len(), 1);
    assert!(repos.items.audit_realm().await.unwrap().transfers.is_empty());
}

async fn a_joint_save_of_one_character_twice_is_refused(repos: Repositories) {
    let a = created(&repos, "Giver").await;
    let snapshot = CharacterSnapshot::of_stats(a.id, a.stats.clone());
    let error = repos
        .characters
        .save_characters([(snapshot.clone(), 1), (snapshot, 2)])
        .await
        .unwrap_err();
    assert!(
        matches!(error, SaveJointError::Repo(RepoError::Unstorable { .. })),
        "{error:?}"
    );
}

/// Joint saves of one pair given in either order of parts all land, in version order (the rows are locked in ascending
/// character order whatever the parts' order, so two of them never deadlock).
async fn two_joint_saves_of_one_pair_in_both_orders_both_land(repos: Repositories) {
    let (a, b) = (created(&repos, "Giver").await, created(&repos, "Taker").await);
    let snapshot = |c: &Character| CharacterSnapshot::of_stats(c.id, c.stats.clone());
    let (first, second) = (
        [(snapshot(&a), 1), (snapshot(&b), 1)],
        [(snapshot(&b), 2), (snapshot(&a), 2)],
    );
    let (one, two) = (repos.characters.clone(), repos.characters.clone());
    // Side by side on the test's runtime: on PostgreSQL each takes a connection of the pool.
    let first = tokio::spawn(async move { one.save_characters(first).await });
    let second = tokio::spawn(async move { two.save_characters(second).await });
    let first = first.await.unwrap();
    let second = second.await.unwrap();
    // Whichever landed first, the other is stored above it or refused as stale (version 1 after 2): never a deadlock.
    assert!(second.is_ok(), "{second:?}");
    assert!(
        first.is_ok() || matches!(first, Err(SaveJointError::Stale(_))),
        "{first:?}"
    );
    assert_eq!(stored(&repos, "Giver").await.save_version, 2);
    assert_eq!(stored(&repos, "Taker").await.save_version, 2);
}

/// A save with realm rows writes the character and the rows together; a stale one writes neither.
async fn a_save_with_realm_rows_writes_both_or_neither(repos: Repositories) {
    let (a, b) = (created(&repos, "Giver").await, created(&repos, "Taker").await);
    let rows = |relation| {
        RealmWrite::Relations(vec![
            RelationRow {
                character: a.id,
                related: b.id,
                relation,
            },
            RelationRow {
                character: b.id,
                related: a.id,
                relation,
            },
        ])
    };
    let mut stats = a.stats.clone();
    stats.gold = 77;
    repos
        .characters
        .save_character_with(CharacterSnapshot::of_stats(a.id, stats.clone()), 1, rows(Some(1)))
        .await
        .unwrap();
    assert_eq!(stored(&repos, "Giver").await.stats.gold, 77);
    assert_eq!(repos.realm.relations(a.id).await.unwrap().len(), 1);
    assert_eq!(repos.realm.relations(b.id).await.unwrap()[0].related, a.id);
    // Stale: the relations stay.
    let error = repos
        .characters
        .save_character_with(CharacterSnapshot::of_stats(a.id, stats), 1, rows(None))
        .await
        .unwrap_err();
    assert!(matches!(error, SaveCharacterError::Stale), "{error:?}");
    assert_eq!(repos.realm.relations(a.id).await.unwrap().len(), 1);
    // A row of a character to itself does not fit: neither is written.
    let mut stats = a.stats.clone();
    stats.gold = 5;
    let error = repos
        .characters
        .save_character_with(
            CharacterSnapshot::of_stats(a.id, stats),
            2,
            RealmWrite::Relations(vec![RelationRow {
                character: a.id,
                related: a.id,
                relation: Some(1),
            }]),
        )
        .await
        .unwrap_err();
    assert!(
        matches!(error, SaveCharacterError::Repo(RepoError::Unstorable { .. })),
        "{error:?}"
    );
    assert_eq!(stored(&repos, "Giver").await.stats.gold, 77);
}

/// The realm's write-behind writes relations alone; clearing one deletes its row.
async fn the_realm_writes_its_rows_alone(repos: Repositories) {
    let (a, b) = (created(&repos, "Giver").await, created(&repos, "Taker").await);
    let row = |relation| RelationRow {
        character: a.id,
        related: b.id,
        relation,
    };
    repos
        .realm
        .apply_realm(RealmWrite::Relations(vec![row(Some(-1))]))
        .await
        .unwrap();
    assert_eq!(repos.realm.relations(a.id).await.unwrap(), vec![row(Some(-1))]);
    repos
        .realm
        .apply_realm(RealmWrite::Relations(vec![row(Some(1))]))
        .await
        .unwrap();
    assert_eq!(repos.realm.relations(a.id).await.unwrap(), vec![row(Some(1))]);
    repos
        .realm
        .apply_realm(RealmWrite::Relations(vec![row(None)]))
        .await
        .unwrap();
    assert!(repos.realm.relations(a.id).await.unwrap().is_empty());
    let unknown = RelationRow {
        character: a.id,
        related: CharacterId::new(999),
        relation: Some(1),
    };
    assert!(
        repos
            .realm
            .apply_realm(RealmWrite::Relations(vec![unknown]))
            .await
            .is_err()
    );
}

/// A friendship's two rows are written in one transaction and deleted together (D162); the relations read with the
/// related characters' names as stored now, a deleted character's left out.
async fn a_friendship_is_written_whole_and_read_with_live_names(repos: Repositories) {
    let (a, b) = (created(&repos, "Giver").await, created(&repos, "Taker").await);
    let c = created(&repos, "Third").await;
    let both = |relation| {
        RealmWrite::Relations(vec![
            RelationRow {
                character: a.id,
                related: b.id,
                relation,
            },
            RelationRow {
                character: b.id,
                related: a.id,
                relation,
            },
        ])
    };
    repos.realm.apply_realm(both(Some(1))).await.unwrap();
    let blocked = RelationRow {
        character: a.id,
        related: c.id,
        relation: Some(-1),
    };
    repos
        .realm
        .apply_realm(RealmWrite::Relations(vec![blocked]))
        .await
        .unwrap();
    let named = repos.realm.named_relations(a.id).await.unwrap();
    let read: Vec<(CharacterId, i16, &str)> = named.iter().map(|r| (r.related, r.relation, r.name.as_str())).collect();
    assert_eq!(read, vec![(b.id, 1, "Taker"), (c.id, -1, "Third")]);
    assert_eq!(repos.realm.named_relations(b.id).await.unwrap()[0].name, "Giver");
    // One write whose second row cannot be stored writes neither row (no half friendship).
    let half = RealmWrite::Relations(vec![
        RelationRow {
            character: b.id,
            related: c.id,
            relation: Some(1),
        },
        RelationRow {
            character: c.id,
            related: CharacterId::new(999_999),
            relation: Some(1),
        },
    ]);
    assert!(repos.realm.apply_realm(half).await.is_err());
    assert_eq!(repos.realm.named_relations(b.id).await.unwrap().len(), 1);
    // Deleted together.
    repos.realm.apply_realm(both(None)).await.unwrap();
    assert_eq!(repos.realm.named_relations(a.id).await.unwrap().len(), 1);
    assert!(repos.realm.named_relations(b.id).await.unwrap().is_empty());
    // A deleted character is left out.
    repos
        .characters
        .delete_character(c.account, c.slot, t0())
        .await
        .unwrap();
    assert!(repos.realm.named_relations(a.id).await.unwrap().is_empty());
}

// The realm audit's rules on hand-made data.

fn event(item: u64, received: bool, character: u64, reference: Option<u64>) -> persistence::TransferEvent {
    persistence::TransferEvent {
        character: CharacterId::new(character),
        item: ItemInstanceId::new(item),
        received,
        key: (1, 0),
        reference: reference.map(|r| r.to_string()),
    }
}

#[test]
fn the_realm_audit_pairs_every_transfer() {
    let mut data = persistence::RealmAuditData::default();
    assert!(audit_realm(&data).is_clean());
    data.transfers = vec![event(5, false, 1, Some(7)), event(5, true, 2, Some(7))];
    assert!(audit_realm(&data).is_clean());
    data.transfers.push(event(5, true, 3, Some(7)));
    assert!(matches!(
        audit_realm(&data).mismatch,
        Some(RealmMismatch::DuplicateReceived { .. })
    ));
    data.transfers = vec![event(5, false, 1, Some(7))];
    assert!(matches!(
        audit_realm(&data).mismatch,
        Some(RealmMismatch::Unpaired { .. })
    ));
    data.escrow = vec![persistence::EscrowRow {
        table: "bazaar_listings",
        item: ItemInstanceId::new(5),
        reference: Some("7".to_owned()),
    }];
    assert!(audit_realm(&data).is_clean(), "held in escrow");
    data.stored = vec![(ItemInstanceId::new(5), CharacterId::new(1))];
    assert_eq!(
        audit_realm(&data).mismatch,
        Some(RealmMismatch::StoredAndEscrowed {
            item: ItemInstanceId::new(5),
            table: "bazaar_listings"
        })
    );
    data = persistence::RealmAuditData {
        transfers: vec![event(6, true, 2, Some(9))],
        ..Default::default()
    };
    let report = audit_realm(&data);
    assert!(matches!(
        report.mismatch,
        Some(RealmMismatch::ReceivedWithoutSent { .. })
    ));
    assert!(
        report.to_json().contains("\"received_without_sent\""),
        "{}",
        report.to_json()
    );
    // The same item sent twice under two references (it came back in between) pairs each with its own.
    data.transfers = vec![
        event(6, false, 1, Some(1)),
        event(6, true, 2, Some(1)),
        event(6, false, 2, Some(2)),
        event(6, true, 1, Some(2)),
    ];
    assert!(audit_realm(&data).is_clean());
}
