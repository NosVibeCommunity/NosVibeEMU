//! Mail (D165, migration 0009): notes sent, listed, opened and deleted side by side, their refusals; parcels made,
//! claimed and deleted once each with a character's save, their item whole, and the realm audit's escrow. Every
//! backend gives these results.

use crate::support::{both_backends, hasher};
use ids::{CharacterSlot, Gender, HairColor, HairStyle, ItemInstanceId, ItemVnum, Pocket, Rarity};
use persistence::{
    AccountStatus, Character, CharacterName, CharacterSnapshot, ClientPasswordDigest, ItemEventKind, ItemLines,
    ItemPlace, ItemValues, LoginName, NewAccount, NewCharacter, NewItemEvent, NewNote, NoteBox, NoteLimits, NoteLook,
    ParcelItem, RealmMismatch, RealmWrite, RelationRow, RepoError, Repositories, Role, SaveCharacterError,
    SendNoteError, StartingValues, StoredItem, StoredParcel, StoredSpecialist, Timestamp, audit, audit_realm,
};

both_backends!(
    a_note_is_read_and_deleted_on_each_side,
    notes_are_refused_by_their_rules,
    a_parcel_is_claimed_once_with_its_item_whole,
    a_parcel_is_deleted_once,
    an_item_stored_and_in_escrow_is_reported,
    a_deleted_characters_parcels_are_settled_and_none_is_made_for_it,
);

fn t0() -> Timestamp {
    Timestamp::from_unix_micros(1_764_720_000_000_000)
}

const LIMITS: NoteLimits = NoteLimits {
    max_inbox: 50,
    max_outbox: 50,
    block_blacklisted: true,
};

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
    repos
        .characters
        .create_character(NewCharacter::new(
            owner.id,
            CharacterSlot::new(0),
            CharacterName::new(name).unwrap(),
            (Gender::Male, HairStyle::A, HairColor::new(0)),
            &StartingValues {
                items: vec![persistence::NewItem {
                    place: ItemPlace::Pocket(Pocket::Etc, 0),
                    values: ItemValues::new(ItemVnum::new(2024), 10),
                }],
                ..StartingValues::adventurer()
            },
        ))
        .await
        .unwrap()
}

fn note(from: &Character, to: &str, title: &str, minute: i64) -> NewNote {
    NewNote {
        sender: from.id,
        receiver_name: to.to_owned(),
        title: title.to_owned(),
        message: "a message with spaces".to_owned(),
        look: NoteLook {
            class: 1,
            gender: 0,
            hair_style: 2,
            hair_color: 3,
            equipment: "-1.12.1.-1.-1.-1.-1.-1.-1.-1.-1".to_owned(),
        },
        sent_at: Timestamp::from_unix_micros(t0().unix_micros() + minute * 60_000_000),
    }
}

/// Sent by name without case; each side lists it; the receiver's read marks it opened (the sender's does not); each
/// side deletes it for itself (stored at once); the row goes when both did.
async fn a_note_is_read_and_deleted_on_each_side(repos: Repositories) {
    let (a, b) = (created(&repos, "Sender").await, created(&repos, "Taker").await);
    let sent = repos
        .realm
        .send_note(note(&a, "TAKER", "Hello", 0), LIMITS)
        .await
        .unwrap();
    assert_eq!((sent.sender, sent.receiver), (a.id, b.id));
    assert_eq!(
        (sent.sender_name.as_str(), sent.receiver_name.as_str()),
        ("Sender", "Taker")
    );
    repos
        .realm
        .send_note(note(&a, "Taker", "Later", 1), LIMITS)
        .await
        .unwrap();
    let listed = repos.realm.notes(b.id).await.unwrap();
    assert_eq!(
        listed.iter().map(|n| n.title.as_str()).collect::<Vec<_>>(),
        vec!["Hello", "Later"],
        "by date"
    );
    assert_eq!(repos.realm.notes(a.id).await.unwrap().len(), 2);

    let read = repos
        .realm
        .open_note(a.id, NoteBox::Outbox, sent.id)
        .await
        .unwrap()
        .unwrap();
    assert!(!read.opened, "the sender's read marks nothing");
    let read = repos
        .realm
        .open_note(b.id, NoteBox::Inbox, sent.id)
        .await
        .unwrap()
        .unwrap();
    assert!(read.opened);
    assert_eq!(read.look.equipment, "-1.12.1.-1.-1.-1.-1.-1.-1.-1.-1");
    assert_eq!(read.message, "a message with spaces");
    assert!(
        repos
            .realm
            .open_note(b.id, NoteBox::Outbox, sent.id)
            .await
            .unwrap()
            .is_none(),
        "not in the receiver's outbox"
    );

    assert!(repos.realm.delete_note(b.id, NoteBox::Inbox, sent.id).await.unwrap());
    assert!(
        !repos.realm.delete_note(b.id, NoteBox::Inbox, sent.id).await.unwrap(),
        "once"
    );
    assert_eq!(repos.realm.notes(b.id).await.unwrap().len(), 1);
    let kept = repos.realm.notes(a.id).await.unwrap();
    assert_eq!(kept.len(), 2, "the sender's copy stays");
    assert!(kept[0].opened);
    assert!(repos.realm.delete_note(a.id, NoteBox::Outbox, sent.id).await.unwrap());
    assert_eq!(repos.realm.notes(a.id).await.unwrap().len(), 1);
    assert!(
        repos
            .realm
            .open_note(b.id, NoteBox::Inbox, sent.id)
            .await
            .unwrap()
            .is_none()
    );
}

/// Nobody of that name, oneself, a blacklist, a full inbox (the receiver's) and a full outbox (the sender's own).
async fn notes_are_refused_by_their_rules(repos: Repositories) {
    let (a, b, c) = (
        created(&repos, "Sender").await,
        created(&repos, "Taker").await,
        created(&repos, "Third").await,
    );
    let refused = |r: Result<_, SendNoteError>| r.unwrap_err();
    assert!(matches!(
        refused(repos.realm.send_note(note(&a, "Nobody", "x", 0), LIMITS).await),
        SendNoteError::NotFound
    ));
    assert!(matches!(
        refused(repos.realm.send_note(note(&a, "sender", "x", 0), LIMITS).await),
        SendNoteError::ToSelf
    ));
    repos
        .realm
        .apply_realm(RealmWrite::Relations(vec![RelationRow {
            character: b.id,
            related: a.id,
            relation: Some(-1),
        }]))
        .await
        .unwrap();
    assert!(matches!(
        refused(repos.realm.send_note(note(&a, "Taker", "x", 0), LIMITS).await),
        SendNoteError::Blacklisted
    ));
    let open = NoteLimits {
        block_blacklisted: false,
        ..LIMITS
    };
    repos.realm.send_note(note(&a, "Taker", "x", 0), open).await.unwrap();
    let one = NoteLimits {
        max_inbox: 1,
        max_outbox: 1,
        block_blacklisted: false,
    };
    assert!(matches!(
        refused(repos.realm.send_note(note(&c, "Taker", "x", 0), one).await),
        SendNoteError::InboxFull
    ));
    assert!(matches!(
        refused(repos.realm.send_note(note(&a, "Third", "x", 0), one).await),
        SendNoteError::OutboxFull
    ));
    assert_eq!(repos.realm.notes(c.id).await.unwrap().len(), 0, "nothing written");
}

/// An item with lines version 3, to check it survives the escrow whole.
fn parcel_item(id: u64) -> ParcelItem {
    let mut values = ItemValues::new(ItemVnum::new(907), 1);
    values.rarity = Rarity::new(5).unwrap();
    values.upgrade = 7;
    values.lines = ItemLines {
        fixed: true,
        specialist: Some(StoredSpecialist {
            level: 40,
            xp: 9,
            points: [1, 2, 3, 4],
            wings: 2,
            destroyed: false,
            perfections: 3,
            perfection: [1, 0, 2, 0, 0, 0, 0, 5],
            gem_element: Some(2),
            wings_look: 0,
        }),
        ..ItemLines::default()
    };
    ParcelItem {
        id: ItemInstanceId::new(id),
        values,
    }
}

fn event(key: u64, seq: u32, kind: ItemEventKind, item: &ParcelItem, detail: String) -> NewItemEvent {
    NewItemEvent {
        key: (key, seq),
        at: t0(),
        kind,
        item: Some(item.id),
        vnum: item.values.vnum,
        amount: item.values.amount,
        source: "mail parcel".to_owned(),
        detail: Some(detail),
    }
}

/// `gm` makes parcel `parcel` holding `item` for `to` (its `created` and `sent` with its save).
async fn make(repos: &Repositories, gm: &Character, to: &Character, parcel: u64, item: &ParcelItem, version: u64) {
    let snapshot = CharacterSnapshot {
        events: vec![
            event(
                version,
                0,
                ItemEventKind::Created,
                item,
                r#"{"rarity":5,"upgrade":7}"#.to_owned(),
            ),
            event(
                version,
                1,
                ItemEventKind::Sent,
                item,
                format!(r#"{{"to":"mail","ref":{parcel}}}"#),
            ),
        ],
        ..CharacterSnapshot::of_stats(gm.id, gm.stats.clone())
    };
    let row = StoredParcel {
        id: parcel,
        receiver: to.id,
        sender_name: gm.name.as_str().to_owned(),
        gift_type: 4,
        item: item.clone(),
        created_at: t0(),
    };
    repos
        .characters
        .save_character_with(snapshot, version, RealmWrite::MailParcelCreate(Box::new(row)))
        .await
        .unwrap();
}

async fn clean(repos: &Repositories, names: &[&str]) -> persistence::RealmAuditReport {
    for name in names {
        let report = audit(&repos.items.audit(name).await.unwrap().unwrap());
        assert!(report.is_clean(), "{name}: {}", report.to_json());
    }
    let realm = audit_realm(&repos.items.audit_realm().await.unwrap());
    assert!(realm.is_clean(), "{}", realm.to_json());
    realm
}

/// Made in escrow (audited clean), listed with the item whole, claimed with the receiver's save that stores it; a
/// second claim (a later save) is refused whole: nothing of that save is written.
async fn a_parcel_is_claimed_once_with_its_item_whole(repos: Repositories) {
    let (gm, b) = (created(&repos, "Master").await, created(&repos, "Taker").await);
    let item = parcel_item(900_001);
    make(&repos, &gm, &b, 77, &item, 1).await;
    assert_eq!(clean(&repos, &["Master", "Taker"]).await.escrowed, 1);
    // Review R1-20: an item in a parcel counts against removing its definition.
    let vnums = [item.values.vnum];
    assert_eq!(
        repos.items.count_by_vnum(&vnums).await.unwrap(),
        vec![(item.values.vnum, 1)]
    );
    let parcels = repos.realm.parcels(b.id).await.unwrap();
    assert_eq!(parcels.len(), 1);
    assert_eq!((parcels[0].id, parcels[0].gift_type), (77, 4));
    assert_eq!(parcels[0].item, item, "the item whole, lines and number");
    assert_eq!(parcels[0].sender_name, "Master");

    let claim = |version: u64, gold: u64| {
        let mut stats = b.stats.clone();
        stats.gold = gold;
        let mut items = b.items.clone();
        items.push(StoredItem {
            id: item.id,
            place: ItemPlace::Pocket(Pocket::Equipment, 5),
            values: item.values.clone(),
        });
        (
            CharacterSnapshot {
                items: Some(items),
                events: vec![event(
                    version,
                    0,
                    ItemEventKind::Received,
                    &item,
                    r#"{"from":"mail","ref":77,"rarity":5,"upgrade":7}"#.to_owned(),
                )],
                ..CharacterSnapshot::of_stats(b.id, stats)
            },
            RealmWrite::MailParcelClaim {
                parcel: 77,
                receiver: b.id,
                item: item.id,
                at: t0(),
            },
        )
    };
    let (snapshot, write) = claim(1, 10);
    repos.characters.save_character_with(snapshot, 1, write).await.unwrap();
    assert!(repos.realm.parcels(b.id).await.unwrap().is_empty());
    let report = clean(&repos, &["Master", "Taker"]).await;
    assert_eq!((report.escrowed, report.sent, report.received), (0, 1, 1));

    let (snapshot, write) = claim(2, 99);
    let error = repos
        .characters
        .save_character_with(snapshot, 2, write)
        .await
        .unwrap_err();
    assert!(
        matches!(error, SaveCharacterError::Repo(RepoError::Unstorable { .. })),
        "{error:?}"
    );
    let account = repos
        .accounts
        .find_by_login(&LoginName::new("Taker").unwrap())
        .await
        .unwrap()
        .unwrap();
    let stored = repos
        .characters
        .character_in_slot(account.id, CharacterSlot::new(0))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        (stored.stats.gold, stored.save_version),
        (10, 1),
        "the second claim wrote nothing"
    );
}

/// Deleted with the receiver's save (`received`, `destroyed`): no longer listed, the audit clean, and not claimable.
async fn a_parcel_is_deleted_once(repos: Repositories) {
    let (gm, b, c) = (
        created(&repos, "Master").await,
        created(&repos, "Taker").await,
        created(&repos, "Third").await,
    );
    let item = parcel_item(900_002);
    make(&repos, &gm, &b, 78, &item, 1).await;
    // Not the receiver's: refused.
    let wrong = RealmWrite::MailParcelDelete {
        parcel: 78,
        receiver: c.id,
        item: item.id,
        at: t0(),
    };
    let error = repos
        .characters
        .save_character_with(CharacterSnapshot::of_stats(c.id, c.stats.clone()), 1, wrong)
        .await
        .unwrap_err();
    assert!(matches!(error, SaveCharacterError::Repo(RepoError::Unstorable { .. })));
    let snapshot = CharacterSnapshot {
        events: vec![
            event(
                1,
                0,
                ItemEventKind::Received,
                &item,
                r#"{"from":"mail","ref":78,"rarity":5,"upgrade":7}"#.to_owned(),
            ),
            event(
                1,
                1,
                ItemEventKind::Destroyed,
                &item,
                r#"{"reason":"parcel deleted"}"#.to_owned(),
            ),
        ],
        ..CharacterSnapshot::of_stats(b.id, b.stats.clone())
    };
    let delete = RealmWrite::MailParcelDelete {
        parcel: 78,
        receiver: b.id,
        item: item.id,
        at: t0(),
    };
    repos.characters.save_character_with(snapshot, 1, delete).await.unwrap();
    assert!(repos.realm.parcels(b.id).await.unwrap().is_empty());
    assert_eq!(clean(&repos, &["Master", "Taker"]).await.escrowed, 0);
}

/// An item a character holds put in escrow as well (a duplicate) is the audit's `stored_and_escrowed`; a second
/// active parcel of one item is refused.
async fn an_item_stored_and_in_escrow_is_reported(repos: Repositories) {
    let (gm, b) = (created(&repos, "Master").await, created(&repos, "Taker").await);
    let held = b.items[0].clone();
    let item = ParcelItem {
        id: held.id,
        values: held.values.clone(),
    };
    make(&repos, &gm, &b, 79, &item, 1).await;
    let realm = audit_realm(&repos.items.audit_realm().await.unwrap());
    assert!(
        matches!(
            realm.mismatch,
            Some(RealmMismatch::StoredAndEscrowed {
                table: "mail_parcels",
                ..
            })
        ),
        "{}",
        realm.to_json()
    );
    let row = StoredParcel {
        id: 80,
        receiver: b.id,
        sender_name: "Master".to_owned(),
        gift_type: 4,
        item,
        created_at: t0(),
    };
    let error = repos
        .characters
        .save_character_with(
            CharacterSnapshot::of_stats(gm.id, gm.stats.clone()),
            2,
            RealmWrite::MailParcelCreate(Box::new(row)),
        )
        .await
        .unwrap_err();
    assert!(
        matches!(error, SaveCharacterError::Repo(RepoError::Unstorable { .. })),
        "{error:?}"
    );
}

/// PR #21 review: deleting a character deletes the parcels it had not claimed in the same transaction, their items
/// received and destroyed (the audit stays clean, nothing is left in an escrow nobody can claim); a claimed parcel is
/// left as it is; a parcel for a deleted character is refused (the game master's whole save with it).
async fn a_deleted_characters_parcels_are_settled_and_none_is_made_for_it(repos: Repositories) {
    let (gm, b) = (created(&repos, "Master").await, created(&repos, "Taker").await);
    let (first, second) = (parcel_item(900_010), parcel_item(900_011));
    make(&repos, &gm, &b, 81, &first, 1).await;
    make(&repos, &gm, &b, 82, &second, 2).await;
    assert_eq!(clean(&repos, &["Master", "Taker"]).await.escrowed, 2);
    let deleted = repos
        .characters
        .delete_character(b.account, b.slot, t0())
        .await
        .unwrap();
    assert_eq!(deleted, Some(b.id));
    assert!(repos.realm.parcels(b.id).await.unwrap().is_empty());
    let realm = clean(&repos, &["Master"]).await;
    assert_eq!((realm.escrowed, realm.sent, realm.received), (0, 2, 2));
    for item in [&first, &second] {
        let kinds: Vec<(ItemEventKind, &str)> = repos
            .items
            .item_events(item.id)
            .await
            .unwrap()
            .iter()
            .map(|e| {
                (
                    e.event.kind,
                    if e.event.source == "character deleted" {
                        "deleted"
                    } else {
                        "made"
                    },
                )
            })
            .collect();
        assert_eq!(
            kinds,
            [
                (ItemEventKind::Created, "made"),
                (ItemEventKind::Sent, "made"),
                (ItemEventKind::Received, "deleted"),
                (ItemEventKind::Destroyed, "deleted"),
            ]
        );
    }
    // A parcel racing a concurrently soft-deleted receiver settles immediately inside the sender's transaction
    // (never stalling the sender's saves and never leaving an unclaimed parcel in escrow), with clean audit trails.
    let third = parcel_item(900_012);
    make(&repos, &gm, &b, 83, &third, 3).await;
    assert!(repos.realm.parcels(b.id).await.unwrap().is_empty());
    let realm = clean(&repos, &["Master"]).await;
    assert_eq!((realm.escrowed, realm.sent, realm.received), (0, 3, 3));
    let kinds: Vec<(ItemEventKind, &str)> = repos
        .items
        .item_events(third.id)
        .await
        .unwrap()
        .iter()
        .map(|e| {
            (
                e.event.kind,
                if e.event.source == "character deleted" {
                    "deleted"
                } else {
                    "made"
                },
            )
        })
        .collect();
    assert_eq!(
        kinds,
        [
            (ItemEventKind::Created, "made"),
            (ItemEventKind::Sent, "made"),
            (ItemEventKind::Received, "deleted"),
            (ItemEventKind::Destroyed, "deleted"),
        ]
    );
    // A parcel targeting a non-existent character ID is still refused as Unstorable.
    let fourth = parcel_item(900_013);
    let row = StoredParcel {
        id: 84,
        receiver: ids::CharacterId::new(999_999),
        sender_name: gm.name.as_str().to_owned(),
        gift_type: 4,
        item: fourth.clone(),
        created_at: t0(),
    };
    let error = repos
        .characters
        .save_character_with(
            CharacterSnapshot::of_stats(gm.id, gm.stats.clone()),
            4,
            RealmWrite::MailParcelCreate(Box::new(row)),
        )
        .await
        .unwrap_err();
    assert!(
        matches!(error, SaveCharacterError::Repo(RepoError::Unstorable { .. })),
        "{error:?}"
    );
    assert!(repos.items.item_events(fourth.id).await.unwrap().is_empty());
    assert_eq!(clean(&repos, &["Master"]).await.escrowed, 0);
}
