//! NosBazaar's rows (migration 0010, D167; `docs/spec/bazaar/bazaar.md` §6): each change written with the acting
//! character's save in one step, the realm's load at start with the sellers' names, and the realm audit's escrow and
//! gold checks. Every backend gives these results.

use crate::support::{both_backends, hasher};
use ids::{CharacterSlot, Gender, HairColor, HairStyle, ItemInstanceId, ItemVnum, Pocket};
use persistence::{
    AccountStatus, Character, CharacterName, CharacterSnapshot, ClientPasswordDigest, ItemEventKind, ItemLines,
    ItemPlace, ItemValues, ListingAudit, ListingRow, LoginName, NewAccount, NewCharacter, NewGoldEvent, NewItem,
    NewItemEvent, RealmAuditData, RealmMismatch, RealmWrite, RepoError, Repositories, Role, SaveCharacterError,
    StartingValues, StoredItem, StoredSpecialist, Timestamp, audit, audit_realm,
};

both_backends!(
    a_listing_holds_its_item_until_claimed_and_audits_clean,
    a_stale_or_oversold_buy_writes_neither,
    a_price_change_needs_nothing_sold,
    a_listing_is_written_only_by_its_seller,
    a_card_keeps_its_lines_in_the_bazaar,
    a_listed_item_counts_against_removing_its_definition,
);

fn t0() -> Timestamp {
    Timestamp::from_unix_micros(1_764_720_000_000_000)
}

const DAY: i64 = 86_400_000_000;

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

fn event(key: u64, kind: ItemEventKind, item: ItemInstanceId, amount: u16, detail: &str) -> NewItemEvent {
    NewItemEvent {
        key: (key, 0),
        at: t0(),
        kind,
        item: Some(item),
        vnum: ItemVnum::new(2024),
        amount,
        source: "bazaar".to_owned(),
        detail: Some(detail.to_owned()),
    }
}

fn gold(key: u64, delta: i64, balance: u64, source: &str) -> NewGoldEvent {
    NewGoldEvent {
        key: (key, 0),
        at: t0(),
        delta,
        balance,
        source: source.to_owned(),
        detail: None,
    }
}

fn row(listing: u64, seller: &Character, item: ItemInstanceId, values: ItemValues) -> ListingRow {
    ListingRow {
        id: listing,
        seller: seller.id,
        item_id: item,
        amount: values.amount,
        item: values,
        sold: 0,
        price: 100,
        package: false,
        medal: false,
        days: 1,
        listed_at: t0(),
        expires_at: Timestamp::from_unix_micros(t0().unix_micros() + DAY),
        gold_held: 0,
        sale_fee_percent: 5,
        version: 1,
    }
}

/// The seller's save that lists its whole etc stack as `listing`: the item gone with a `sent`, the fee paid.
fn listed(seller: &Character, listing: u64, version: u64) -> (CharacterSnapshot, RealmWrite) {
    let item = seller.items[0].clone();
    let mut stats = seller.stats.clone();
    stats.gold = 1_000;
    let snapshot = CharacterSnapshot {
        items: Some(Vec::new()),
        events: vec![event(
            version,
            ItemEventKind::Sent,
            item.id,
            10,
            &format!(r#"{{"to":"bazaar","ref":{listing}}}"#),
        )],
        gold_events: vec![gold(version, 1_000, 1_000, "command")],
        ..CharacterSnapshot::of_stats(seller.id, stats)
    };
    (
        snapshot,
        RealmWrite::BazaarList(Box::new(row(listing, seller, item.id, item.values))),
    )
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

/// A buyer's save: a new item numbered `fresh` of `amount` (created from the listing), the gold paid.
fn bought(buyer: &Character, fresh: ItemInstanceId, listing: u64, version: u64, amount: u16) -> CharacterSnapshot {
    let mut items = buyer.items.clone();
    items.push(StoredItem {
        id: fresh,
        place: ItemPlace::Pocket(Pocket::Etc, 1),
        values: ItemValues::new(ItemVnum::new(2024), amount),
    });
    let mut stats = buyer.stats.clone();
    let paid = 100 * u64::from(amount);
    stats.gold = 10_000 - paid;
    CharacterSnapshot {
        items: Some(items),
        events: vec![NewItemEvent {
            amount,
            ..event(
                version,
                ItemEventKind::Created,
                fresh,
                amount,
                &format!(r#"{{"from":"bazaar","ref":{listing},"rarity":0,"upgrade":0}}"#),
            )
        }],
        gold_events: vec![
            gold(version, 10_000, 10_000, "command"),
            NewGoldEvent {
                key: (version, 1),
                ..gold(version, -(paid as i64), 10_000 - paid, &format!("bazaar buy {listing}"))
            },
        ],
        ..CharacterSnapshot::of_stats(buyer.id, stats)
    }
}

/// D156, D167: listed (the item only in the listing, `sent` paired by the escrow row), bought in part (a new item for
/// the buyer, the gold held), claimed (the rest back with its number, `received` paired; the gold paid out); the load
/// reads the listing with its seller's name; both audits are clean throughout.
async fn a_listing_holds_its_item_until_claimed_and_audits_clean(repos: Repositories) {
    let (seller, buyer) = (created(&repos, "Seller").await, created(&repos, "Buyer").await);
    let item = seller.items[0].id;
    let listing = 7_001;
    let (snapshot, write) = listed(&seller, listing, 1);
    repos.characters.save_character_with(snapshot, 1, write).await.unwrap();
    assert!(
        stored(&repos, "Seller").await.items.is_empty(),
        "the item left the inventory"
    );
    let loaded = repos.realm.load_bazaar_listings().await.unwrap();
    assert_eq!(loaded.len(), 1);
    assert_eq!(loaded[0].seller_name, "Seller");
    assert_eq!(loaded[0].row.item_id, item);
    assert_eq!(loaded[0].row.item.amount, 10);
    clean(&repos, &["Seller"]).await;

    let fresh = ItemInstanceId::new(repos.items.reserve_item_ids(1).await.unwrap()[0].first.get());
    repos
        .characters
        .save_character_with(
            bought(&buyer, fresh, listing, 1, 4),
            1,
            RealmWrite::BazaarBuy {
                listing,
                version: 1,
                amount: 4,
                gold: 400,
            },
        )
        .await
        .unwrap();
    let after = &repos.realm.load_bazaar_listings().await.unwrap()[0].row;
    assert_eq!((after.sold, after.gold_held, after.version), (4, 400, 2));
    clean(&repos, &["Seller", "Buyer"]).await;

    // The claim: the six unsold back with the item's number, the 400 less the 5 % fee.
    let mut stats = stored(&repos, "Seller").await.stats;
    stats.gold = 1_000 + 380;
    let claim = CharacterSnapshot {
        items: Some(vec![StoredItem {
            id: item,
            place: ItemPlace::Pocket(Pocket::Etc, 0),
            values: ItemValues::new(ItemVnum::new(2024), 6),
        }]),
        events: vec![event(
            2,
            ItemEventKind::Received,
            item,
            6,
            &format!(r#"{{"from":"bazaar","ref":{listing},"rarity":0,"upgrade":0}}"#),
        )],
        gold_events: vec![gold(2, 380, 1_380, &format!("bazaar claim {listing}"))],
        ..CharacterSnapshot::of_stats(seller.id, stats)
    };
    repos
        .characters
        .save_character_with(
            claim,
            2,
            RealmWrite::BazaarClaim {
                listing,
                seller: seller.id,
                version: 2,
            },
        )
        .await
        .unwrap();
    assert!(repos.realm.load_bazaar_listings().await.unwrap().is_empty());
    assert_eq!(stored(&repos, "Seller").await.items[0].values.amount, 6);
    clean(&repos, &["Seller", "Buyer"]).await;
}

/// Review R1-20 (Batch B's guard, extended to the bazaar): an item in a listing is out of every inventory but still
/// saved, so it counts against a content change that removes its definition, until its claim brings it back.
async fn a_listed_item_counts_against_removing_its_definition(repos: Repositories) {
    let seller = created(&repos, "Seller").await;
    let vnum = seller.items[0].values.vnum;
    assert_eq!(repos.items.count_by_vnum(&[vnum]).await.unwrap(), vec![(vnum, 1)]);
    let (snapshot, write) = listed(&seller, 7_002, 1);
    repos.characters.save_character_with(snapshot, 1, write).await.unwrap();
    assert!(stored(&repos, "Seller").await.items.is_empty());
    assert_eq!(
        repos.items.count_by_vnum(&[vnum]).await.unwrap(),
        vec![(vnum, 1)],
        "the listed item counts"
    );
    assert_eq!(repos.items.count_by_vnum(&[ItemVnum::new(1)]).await.unwrap(), vec![]);
}

/// The optimistic checks: a buy of another version, or of more than is left, writes neither the listing nor the
/// buyer.
async fn a_stale_or_oversold_buy_writes_neither(repos: Repositories) {
    let (seller, buyer) = (created(&repos, "Seller").await, created(&repos, "Buyer").await);
    let listing = 7_002;
    let (snapshot, write) = listed(&seller, listing, 1);
    repos.characters.save_character_with(snapshot, 1, write).await.unwrap();
    let fresh = ItemInstanceId::new(repos.items.reserve_item_ids(1).await.unwrap()[0].first.get());
    for (version, amount) in [(2, 1), (1, 11)] {
        let error = repos
            .characters
            .save_character_with(
                bought(&buyer, fresh, listing, 1, amount.min(10)),
                1,
                RealmWrite::BazaarBuy {
                    listing,
                    version,
                    amount,
                    gold: 100 * u64::from(amount),
                },
            )
            .await
            .unwrap_err();
        assert!(
            matches!(error, SaveCharacterError::Repo(RepoError::Unstorable { .. })),
            "{error:?}"
        );
    }
    assert_eq!(stored(&repos, "Buyer").await.items.len(), 1, "the buyer is not saved");
    let after = &repos.realm.load_bazaar_listings().await.unwrap()[0].row;
    assert_eq!((after.sold, after.gold_held, after.version), (0, 0, 1));
    clean(&repos, &["Seller", "Buyer"]).await;
}

/// `c_mod` (D167): the price changes, and the version moves, only while nothing is sold.
async fn a_price_change_needs_nothing_sold(repos: Repositories) {
    let (seller, buyer) = (created(&repos, "Seller").await, created(&repos, "Buyer").await);
    let listing = 7_003;
    let (snapshot, write) = listed(&seller, listing, 1);
    repos.characters.save_character_with(snapshot, 1, write).await.unwrap();
    let stats = stored(&repos, "Seller").await.stats;
    let change = |version| RealmWrite::BazaarMod {
        listing,
        seller: seller.id,
        version,
        price: 250,
    };
    repos
        .characters
        .save_character_with(CharacterSnapshot::of_stats(seller.id, stats.clone()), 2, change(1))
        .await
        .unwrap();
    let after = &repos.realm.load_bazaar_listings().await.unwrap()[0].row;
    assert_eq!((after.price, after.version), (250, 2));
    let fresh = ItemInstanceId::new(repos.items.reserve_item_ids(1).await.unwrap()[0].first.get());
    let mut snapshot = bought(&buyer, fresh, listing, 1, 1);
    let paid = 250;
    snapshot.stats.gold = 10_000 - paid;
    snapshot.gold_events[1].delta = -(paid as i64);
    snapshot.gold_events[1].balance = 10_000 - paid;
    repos
        .characters
        .save_character_with(
            snapshot,
            1,
            RealmWrite::BazaarBuy {
                listing,
                version: 2,
                amount: 1,
                gold: paid,
            },
        )
        .await
        .unwrap();
    let error = repos
        .characters
        .save_character_with(CharacterSnapshot::of_stats(seller.id, stats), 3, change(3))
        .await
        .unwrap_err();
    assert!(
        matches!(error, SaveCharacterError::Repo(RepoError::Unstorable { .. })),
        "{error:?}"
    );
    clean(&repos, &["Seller", "Buyer"]).await;
}

/// A listing, a claim and a price change are written only with their seller's save.
async fn a_listing_is_written_only_by_its_seller(repos: Repositories) {
    let (seller, other) = (created(&repos, "Seller").await, created(&repos, "Other").await);
    let (_, write) = listed(&seller, 7_004, 1);
    let error = repos
        .characters
        .save_character_with(CharacterSnapshot::of_stats(other.id, other.stats.clone()), 1, write)
        .await
        .unwrap_err();
    assert!(
        matches!(
            error,
            SaveCharacterError::Repo(RepoError::Unstorable {
                column: "bazaar_listings.seller_id"
            })
        ),
        "{error:?}"
    );
    assert!(repos.realm.load_bazaar_listings().await.unwrap().is_empty());
}

/// A specialist card's progress (lines version 3) comes back from the bazaar whole.
async fn a_card_keeps_its_lines_in_the_bazaar(repos: Repositories) {
    let seller = created(&repos, "Seller").await;
    let (snapshot, write) = listed(&seller, 7_005, 1);
    let RealmWrite::BazaarList(mut listing) = write else {
        unreachable!()
    };
    listing.item.amount = 1;
    listing.amount = 1;
    listing.item.upgrade = 7;
    listing.item.lines = ItemLines {
        specialist: Some(StoredSpecialist {
            level: 80,
            xp: 1_234,
            points: [10, 20, 30, 40],
            wings: 2,
            destroyed: false,
            perfections: 50,
            perfection: [1, 2, 3, 4, 5, 6, 7, 8],
            gem_element: Some(2),
            wings_look: 3,
        }),
        ..ItemLines::default()
    };
    repos
        .characters
        .save_character_with(snapshot, 1, RealmWrite::BazaarList(listing.clone()))
        .await
        .unwrap();
    let loaded = repos.realm.load_bazaar_listings().await.unwrap();
    assert_eq!(loaded[0].row, *listing);
}

/// The realm audit's gold check (D167): a listing holding other gold than its price times what was sold is named.
#[test]
fn the_realm_audit_finds_gold_made_in_a_listing() {
    let data = RealmAuditData {
        listings: vec![
            ListingAudit {
                id: 1,
                item: ItemInstanceId::new(5),
                price: 100,
                sold: 2,
                gold_held: 200,
            },
            ListingAudit {
                id: 2,
                item: ItemInstanceId::new(6),
                price: 100,
                sold: 2,
                gold_held: 300,
            },
        ],
        ..RealmAuditData::default()
    };
    let report = audit_realm(&data);
    assert_eq!(
        report.mismatch,
        Some(RealmMismatch::GoldHeld {
            listing: 2,
            held: 300,
            expected: 200
        })
    );
    assert!(report.to_json().contains(r#""kind":"gold_held""#));
}
