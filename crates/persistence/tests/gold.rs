//! The gold log (migration 0006, D140) and the audit (D142, `docs/spec/economy/audit.md`): every backend gives these
//! results; the audit's rules on hand-made data.

use crate::support::{both_backends, hasher};
use ids::{CharacterId, CharacterSlot, Gender, HairColor, HairStyle, ItemInstanceId, ItemVnum, Rarity};
use persistence::{
    AccountStatus, AuditData, Character, CharacterName, CharacterSnapshot, ClientPasswordDigest, ItemEventKind,
    ItemPlace, ItemValues, LoginName, Mismatch, NewAccount, NewCharacter, NewGoldEvent, NewItem, NewItemEvent,
    RepoError, Repositories, Role, SaveCharacterError, StartingValues, StoredItem, Timestamp, audit,
};

both_backends!(
    a_gold_event_carried_twice_is_stored_once_and_audits_clean,
    a_stale_save_writes_no_gold_event,
    an_unstorable_gold_event_refuses_the_save,
    the_audit_finds_a_gold_change_outside_the_log,
    the_audit_finds_a_destroyed_item_still_stored,
    the_audit_of_an_unknown_name_is_none,
);

fn t0() -> Timestamp {
    Timestamp::from_unix_micros(1_764_720_000_123_457)
}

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
            place: ItemPlace::Pocket(ids::Pocket::Etc, 0),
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

fn gold(key: (u64, u32), delta: i64, balance: u64) -> NewGoldEvent {
    NewGoldEvent {
        key,
        at: t0(),
        delta,
        balance,
        source: "pickup".to_owned(),
        detail: None,
    }
}

/// A snapshot of `character` with `gold` and the gold events `events`, its items as stored.
fn snapshot(character: &Character, gold: u64, events: Vec<NewGoldEvent>) -> CharacterSnapshot {
    let mut stats = character.stats.clone();
    stats.gold = gold;
    CharacterSnapshot {
        items: Some(character.items.clone()),
        gold_events: events,
        ..CharacterSnapshot::of_stats(character.id, stats)
    }
}

async fn audited(repos: &Repositories, name: &str) -> persistence::AuditReport {
    audit(&repos.items.audit(name).await.unwrap().expect("a live character"))
}

/// D140: a gold event is keyed by the first snapshot that carried it; a later snapshot carries it again and it is
/// stored once. The chain then audits clean, and the audit finds the character without regard to case.
async fn a_gold_event_carried_twice_is_stored_once_and_audits_clean(repos: Repositories) {
    let hero = created(&repos, "Hero").await;
    let first = gold((3, 0), 50, 50);
    let save = |gold, events, version| {
        let repos = repos.clone();
        let snapshot = snapshot(&hero, gold, events);
        async move { repos.characters.save_character(snapshot, version).await }
    };
    save(50, vec![first.clone()], 3).await.unwrap();
    save(30, vec![first, gold((4, 0), -20, 30)], 4).await.unwrap();
    let data = repos.items.audit("hERO").await.unwrap().unwrap();
    assert_eq!(data.character, hero.id);
    assert_eq!(data.name, "Hero");
    assert_eq!(data.gold, 30);
    assert_eq!(
        data.gold_events
            .iter()
            .map(|e| (e.key, e.delta, e.balance))
            .collect::<Vec<_>>(),
        [((3, 0), 50, 50), ((4, 0), -20, 30)]
    );
    assert_eq!(data.gold_events[0].at, t0());
    let report = audit(&data);
    assert!(report.is_clean(), "{}", report.to_json());
    assert_eq!((report.gold_events, report.items, report.item_events), (2, 1, 1));
}

/// Plan §9: a stale save writes no gold event either.
async fn a_stale_save_writes_no_gold_event(repos: Repositories) {
    let hero = created(&repos, "Hero").await;
    repos
        .characters
        .save_character(snapshot(&hero, 0, Vec::new()), 5)
        .await
        .unwrap();
    let refused = repos
        .characters
        .save_character(snapshot(&hero, 9, vec![gold((4, 0), 9, 9)]), 5)
        .await;
    assert!(matches!(refused, Err(SaveCharacterError::Stale)), "{refused:?}");
    let data = repos.items.audit("Hero").await.unwrap().unwrap();
    assert!(data.gold_events.is_empty());
    assert_eq!(data.gold, 0);
}

/// A gold event that does not fit its columns refuses the whole save.
async fn an_unstorable_gold_event_refuses_the_save(repos: Repositories) {
    let hero = created(&repos, "Hero").await;
    for (event, column) in [
        (gold((3, 0), 0, 0), "gold_events.delta"),
        (gold((3, 0), 1, u64::MAX), "gold_events.balance"),
        (
            NewGoldEvent {
                detail: Some("[1]".to_owned()),
                ..gold((3, 0), 1, 1)
            },
            "gold_events.detail",
        ),
    ] {
        let refused = repos
            .characters
            .save_character(snapshot(&hero, 1, vec![event]), 3)
            .await;
        assert!(
            matches!(refused, Err(SaveCharacterError::Repo(RepoError::Unstorable { column: c })) if c == column),
            "{refused:?}"
        );
    }
    assert!(repos.items.audit("Hero").await.unwrap().unwrap().gold_events.is_empty());
}

/// D142: gold stored that the log does not explain is the audit's first mismatch.
async fn the_audit_finds_a_gold_change_outside_the_log(repos: Repositories) {
    let hero = created(&repos, "Hero").await;
    repos
        .characters
        .save_character(snapshot(&hero, 70, vec![gold((3, 0), 50, 50)]), 3)
        .await
        .unwrap();
    let report = audited(&repos, "Hero").await;
    assert_eq!(report.mismatch, Some(Mismatch::GoldStored { balance: 50, gold: 70 }));
    assert!(
        report.to_json().contains("\"kind\":\"gold_stored\""),
        "{}",
        report.to_json()
    );
}

/// D142: an item stored after its `destroyed` event.
async fn the_audit_finds_a_destroyed_item_still_stored(repos: Repositories) {
    let hero = created(&repos, "Hero").await;
    let item = hero.items[0].id;
    let destroyed = NewItemEvent {
        key: (3, 0),
        at: t0(),
        kind: ItemEventKind::Destroyed,
        item: Some(item),
        vnum: ItemVnum::new(2024),
        amount: 10,
        source: "client b_i".to_owned(),
        detail: None,
    };
    repos
        .characters
        .save_character(
            CharacterSnapshot {
                events: vec![destroyed],
                ..snapshot(&hero, 0, Vec::new())
            },
            3,
        )
        .await
        .unwrap();
    let report = audited(&repos, "Hero").await;
    assert_eq!(
        report.mismatch,
        Some(Mismatch::StoredButDestroyed { item, key: (3, 0) })
    );
}

async fn the_audit_of_an_unknown_name_is_none(repos: Repositories) {
    created(&repos, "Hero").await;
    assert_eq!(repos.items.audit("Nobody").await.unwrap(), None);
}

// The audit's rules on hand-made data (no store).

fn data() -> AuditData {
    AuditData {
        character: CharacterId::new(1),
        name: "Hero".to_owned(),
        gold: 0,
        items: Vec::new(),
        gold_events: Vec::new(),
        item_events: Vec::new(),
    }
}

fn stored(id: u64, rarity: i8, upgrade: u8) -> StoredItem {
    let mut values = ItemValues::new(ItemVnum::new(1), 1);
    values.rarity = Rarity::new(rarity).unwrap();
    values.upgrade = upgrade;
    StoredItem {
        id: ItemInstanceId::new(id),
        place: ItemPlace::Pocket(ids::Pocket::Equipment, 0),
        values,
    }
}

fn item_event(key: u64, id: u64, kind: ItemEventKind, detail: Option<&str>) -> NewItemEvent {
    NewItemEvent {
        key: (key, 0),
        at: t0(),
        kind,
        item: Some(ItemInstanceId::new(id)),
        vnum: ItemVnum::new(1),
        amount: 1,
        source: "test".to_owned(),
        detail: detail.map(str::to_owned),
    }
}

#[test]
fn the_gold_chain_starts_from_any_balance_not_below_zero() {
    let mut d = data();
    d.gold = 130;
    d.gold_events = vec![gold((1, 0), 30, 100), gold((2, 0), 30, 130)];
    assert!(audit(&d).is_clean(), "the history before the log was 70");
    d.gold_events[0] = gold((1, 0), 130, 100);
    assert!(
        matches!(audit(&d).mismatch, Some(Mismatch::GoldChain { key: (1, 0), .. })),
        "it would start at -30"
    );
    d.gold_events = vec![gold((1, 0), 30, 100), gold((2, 0), 31, 130)];
    assert_eq!(
        audit(&d).mismatch,
        Some(Mismatch::GoldChain {
            key: (2, 0),
            expected: 131,
            balance: 130
        })
    );
    d.gold_events.clear();
    assert!(audit(&d).is_clean(), "no log: nothing to chain");
}

#[test]
fn every_stored_item_was_created_and_every_created_one_is_stored_or_destroyed() {
    let mut d = data();
    d.items = vec![stored(5, 0, 0)];
    assert_eq!(
        audit(&d).mismatch,
        Some(Mismatch::NotCreated {
            item: ItemInstanceId::new(5)
        })
    );
    d.item_events = vec![item_event(0, 5, ItemEventKind::Created, None)];
    assert!(audit(&d).is_clean());
    d.item_events.push(item_event(1, 6, ItemEventKind::Created, None));
    assert_eq!(
        audit(&d).mismatch,
        Some(Mismatch::Lost {
            item: ItemInstanceId::new(6)
        })
    );
    d.item_events.push(item_event(2, 6, ItemEventKind::Destroyed, None));
    assert!(audit(&d).is_clean());
}

#[test]
fn a_changed_event_names_the_values_after_it() {
    let mut d = data();
    d.items = vec![stored(5, 7, 5)];
    d.item_events = vec![
        item_event(0, 5, ItemEventKind::Created, Some(r#"{"rarity":3,"upgrade":0}"#)),
        item_event(
            1,
            5,
            ItemEventKind::Changed,
            Some(r#"{"roll":4231,"of":10000,"upgrade":[4,5]}"#),
        ),
        item_event(2, 5, ItemEventKind::Changed, Some(r#"{"rarity":7}"#)),
    ];
    assert!(audit(&d).is_clean());
    d.items = vec![stored(5, 7, 4)];
    assert_eq!(
        audit(&d).mismatch,
        Some(Mismatch::Values {
            item: ItemInstanceId::new(5),
            value: "upgrade",
            logged: 5,
            stored: 4
        })
    );
    d.item_events.push(item_event(3, 5, ItemEventKind::Changed, None));
    assert_eq!(
        audit(&d).mismatch,
        Some(Mismatch::ChangedWithoutValues {
            item: ItemInstanceId::new(5),
            key: (3, 0)
        })
    );
}

/// The item trail is an ordered state (D155): `created`/`received` hold the item, `destroyed`/`sent` let go of it, and
/// held at the end ⇔ stored. An item that leaves and comes back (A → B → A) is held again.
#[test]
fn the_item_trail_holds_from_arrival_to_departure_in_order() {
    let mut d = data();
    d.item_events = vec![
        item_event(0, 5, ItemEventKind::Created, Some(r#"{"rarity":0,"upgrade":0}"#)),
        item_event(1, 5, ItemEventKind::Sent, Some(r#"{"to":2,"ref":7}"#)),
    ];
    assert!(audit(&d).is_clean(), "sent away and not stored");
    d.items = vec![stored(5, 0, 0)];
    assert_eq!(
        audit(&d).mismatch,
        Some(Mismatch::StoredButDestroyed {
            item: ItemInstanceId::new(5),
            key: (1, 0)
        }),
        "stored after it was sent"
    );
    // It comes back from B, upgraded there: the received values are the stored ones.
    d.item_events.push(item_event(
        2,
        5,
        ItemEventKind::Received,
        Some(r#"{"from":2,"ref":8,"rarity":0,"upgrade":3}"#),
    ));
    d.items = vec![stored(5, 0, 3)];
    assert!(audit(&d).is_clean(), "{:?}", audit(&d).mismatch);
    d.items = vec![stored(5, 0, 2)];
    assert!(matches!(
        audit(&d).mismatch,
        Some(Mismatch::Values { value: "upgrade", .. })
    ));
    d.items.clear();
    assert_eq!(
        audit(&d).mismatch,
        Some(Mismatch::Lost {
            item: ItemInstanceId::new(5)
        }),
        "received and not stored"
    );
    // A receiver's own trail: received, never created.
    let mut b = data();
    b.items = vec![stored(9, 1, 0)];
    b.item_events = vec![item_event(
        4,
        9,
        ItemEventKind::Received,
        Some(r#"{"from":1,"ref":7,"rarity":1,"upgrade":0}"#),
    )];
    assert!(audit(&b).is_clean());
}

/// `characters.extra` version 5 keeps every option's bit (`{"bits": n}`); a version 4 row's five named options read
/// into their bits, and its missing mute, medal and family leave read as none.
#[test]
fn version_four_options_read_as_their_bits() {
    let v4 = r#"{"dignity":100.0,"sp_points":1,"sp_additional_points":0,"miniland_points":0,"max_pets":10,
        "max_partners":3,"options":{"quick_get_up":true,"ui_blocked":false,"pet_auto_revive":true,
        "partner_auto_revive":false,"hide_hat":true}}"#;
    let extra: persistence::CharacterExtra = serde_json::from_str(v4).unwrap();
    let options = extra.options;
    assert!(options.get(persistence::CharacterOptions::QUICK_GET_UP));
    assert!(!options.get(persistence::CharacterOptions::UI_BLOCKED));
    assert!(options.pet_auto_revive() && !options.partner_auto_revive() && options.hide_hat());
    assert_eq!(
        (extra.muted_until, extra.bazaar_medal, extra.family_left_at),
        (None, None, None)
    );
    let written = serde_json::to_string(&extra).unwrap();
    assert!(written.contains(r#""options":{"bits":33824}"#), "{written}");
    let back: persistence::CharacterExtra = serde_json::from_str(&written).unwrap();
    assert_eq!(back, extra);
}
