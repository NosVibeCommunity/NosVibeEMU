//! NosBazaar in the realm (D167, `docs/spec/bazaar/bazaar.md` §4–§5): the global sort and filters of a search, one's
//! own listings, the decisions before a reservation (cross-channel buy races, buy against claim), what a stored
//! operation changes and whom it tells, and the text of every bazaar message.

use ids::{ChannelId, CharacterId, Class, Gender, ItemInstanceId, MapId};
use realm::text::{answer_of, answer_text, inbound_of, inbound_text, listing_of, listing_text};
use realm::{
    BazaarAnswer, BazaarOp, BazaarOpKind, BazaarRequest, Listing, ListingStatus, Presence, Profile, Realm, RealmAnswer,
    RealmInbound, RealmOp, RealmOutbound, RealmRecording, RealmRequest, RealmWrite, Refusal, SearchKeys, SearchQuery,
    Tick, WriteResult,
};

const NOW: i64 = 1_800_000_000_000_000;
const DAY: i64 = 86_400_000_000;

fn listing(id: u64, seller: u64, vnum: u32, amount: u16, price: u64) -> Listing {
    Listing {
        id,
        seller: CharacterId::new(seller),
        seller_name: format!("Seller {seller}").into(),
        item_id: ItemInstanceId::new(id * 10),
        vnum,
        item: format!("id={} vnum={vnum} amount={amount} rarity=0 upgrade=0 lines=0", id * 10).into(),
        amount,
        sold: 0,
        price,
        package: false,
        medal: false,
        days: 1,
        listed_at: NOW - DAY / 2,
        expires_at: NOW + DAY / 2,
        gold_held: 0,
        sale_fee_percent: 5,
        version: 1,
        keys: SearchKeys {
            category: 9,
            subs: [1, 0],
            ..SearchKeys::default()
        },
    }
}

fn enter(realm: &mut Realm, shard: u16, id: u64, channel: u8) {
    realm.handle(
        RealmInbound::Request {
            shard,
            request: RealmRequest::Presence(Presence::Entered {
                character: CharacterId::new(id),
                profile: Box::new(Profile {
                    name: format!("Seller {id}").into(),
                    channel: ChannelId::new(channel),
                    map: MapId::new(1),
                    level: 10,
                    hero_level: 0,
                    class: Class::Adventurer,
                    gender: Gender::Male,
                    options: 0,
                    muted_until: None,
                    family: None,
                }),
            }),
        },
        Tick(0),
    );
}

fn query(order: u8, page: u16) -> SearchQuery {
    SearchQuery {
        page,
        page_size: 2,
        order,
        ..SearchQuery::default()
    }
}

fn ids(found: &[Listing]) -> Vec<u64> {
    found.iter().map(|l| l.id).collect()
}

/// Research 3 §B6.7: the reference sorts per item and pages per item; ours sorts every listing found, then pages.
#[test]
fn a_search_sorts_across_items_then_pages() {
    let realm = Realm::with_listings([
        listing(1, 9, 100, 5, 300),
        listing(2, 9, 200, 1, 100),
        listing(3, 9, 100, 9, 200),
        listing(4, 9, 300, 3, 100),
    ]);
    let bazaar = realm.bazaar();
    assert_eq!(
        ids(&bazaar.search(&query(0, 0), NOW)),
        [2, 4],
        "cheapest first, ties by number"
    );
    assert_eq!(ids(&bazaar.search(&query(0, 1), NOW)), [3, 1]);
    assert!(bazaar.search(&query(0, 2), NOW).is_empty());
    assert_eq!(ids(&bazaar.search(&query(1, 0), NOW)), [1, 3]);
    assert_eq!(ids(&bazaar.search(&query(2, 0), NOW)), [2, 4], "fewest left first");
    assert_eq!(ids(&bazaar.search(&query(3, 0), NOW)), [3, 1]);
    // The name search's items, then the order over them.
    let named = SearchQuery {
        vnums: Box::new([300, 100]),
        page_size: 30,
        ..SearchQuery::default()
    };
    assert_eq!(ids(&bazaar.search(&named, NOW)), [4, 3, 1]);
}

#[test]
fn a_search_filters_by_the_listings_keys_and_shows_only_what_is_for_sale() {
    let mut sword = listing(1, 9, 1, 1, 500);
    sword.keys = SearchKeys {
        category: 1,
        subs: [1, 0],
        level: 3,
        rarity: 8,
        upgrade: 6,
    };
    let mut champion = listing(2, 9, 2, 1, 500);
    champion.keys = SearchKeys {
        category: 1,
        subs: [2, 0],
        level: 14,
        rarity: 1,
        upgrade: 1,
    };
    let mut expired = listing(3, 9, 3, 1, 500);
    expired.expires_at = NOW;
    let mut sold_out = listing(4, 9, 3, 1, 500);
    sold_out.sold = 1;
    sold_out.gold_held = 500;
    let realm = Realm::with_listings([sword, champion, expired, sold_out]);
    let find = |q: SearchQuery| ids(&realm.bazaar().search(&SearchQuery { page_size: 30, ..q }, NOW));
    assert_eq!(
        find(SearchQuery::default()),
        [1, 2],
        "the expired and the sold out are not for sale"
    );
    assert_eq!(
        find(SearchQuery {
            category: 1,
            sub: 2,
            ..SearchQuery::default()
        }),
        [2]
    );
    assert_eq!(
        find(SearchQuery {
            level: 11,
            ..SearchQuery::default()
        }),
        [2],
        "champion gear: every champion band"
    );
    assert_eq!(
        find(SearchQuery {
            level: 3,
            rarity: 8,
            upgrade: 6,
            ..SearchQuery::default()
        }),
        [1]
    );
    assert!(
        find(SearchQuery {
            category: 5,
            ..SearchQuery::default()
        })
        .is_empty()
    );
}

#[test]
fn own_listings_come_newest_first_by_status() {
    let mut sold_out = listing(2, 9, 1, 1, 10);
    sold_out.sold = 1;
    let mut expired = listing(3, 9, 1, 1, 10);
    expired.expires_at = NOW - 1;
    let realm = Realm::with_listings([listing(1, 9, 1, 1, 10), sold_out, expired, listing(4, 8, 1, 1, 10)]);
    let bazaar = realm.bazaar();
    let seller = CharacterId::new(9);
    assert_eq!(ids(&bazaar.mine(seller, 0, 0, 30, NOW)), [3, 2, 1]);
    assert_eq!(ids(&bazaar.mine(seller, 0, 1, 2, NOW)), [1]);
    assert_eq!(ids(&bazaar.mine(seller, 1, 0, 30, NOW)), [1]);
    assert_eq!(ids(&bazaar.mine(seller, 2, 0, 30, NOW)), [2]);
    assert_eq!(ids(&bazaar.mine(seller, 3, 0, 30, NOW)), [3]);
    let expired = bazaar.get(3).unwrap();
    assert_eq!(
        (expired.status(NOW), expired.minutes_left(NOW)),
        (ListingStatus::Expired, -1)
    );
    assert_eq!(bazaar.get(1).unwrap().minutes_left(NOW), 720);
}

fn op(kind: BazaarOpKind, character: u64, listing: u64, amount: u16, price: u64) -> BazaarOp {
    BazaarOp {
        kind,
        character: CharacterId::new(character),
        listing,
        amount,
        price,
        now: NOW,
        max_listings: 2,
        page_size: 30,
        item: None,
        source: None,
        write: RealmWrite::None,
    }
}

fn reserve(realm: &mut Realm, shard: u16, character: u64, op: BazaarOp) -> RealmAnswer {
    let out = realm.handle(
        RealmInbound::Request {
            shard,
            request: RealmRequest::Reserve {
                character: CharacterId::new(character),
                op: RealmOp::Bazaar(Box::new(op)),
            },
        },
        Tick(1),
    );
    match out.as_slice() {
        [RealmOutbound::ToShard { shard: to, answer }] => {
            assert_eq!(*to, shard, "answered to the shard that asked");
            answer.clone()
        }
        other => panic!("one answer expected: {other:?}"),
    }
}

fn refused(answer: &RealmAnswer) -> Option<Refusal> {
    match answer {
        RealmAnswer::Refused { why, .. } => Some(*why),
        _ => None,
    }
}

fn reserved(answer: &RealmAnswer) -> (realm::RealmOpId, BazaarOp) {
    match answer {
        RealmAnswer::Reserved {
            op_id,
            op: RealmOp::Bazaar(op),
            ..
        } => (*op_id, (**op).clone()),
        other => panic!("not reserved: {other:?}"),
    }
}

/// Two buyers on two channels at once: the first reserves, the second is refused at once (the listing is locked);
/// a buy at another price, of more than is left, of a package in part, or of one's own listing is refused.
#[test]
fn cross_channel_buyers_settle_in_arrival_order() {
    let mut package = listing(2, 9, 1, 5, 10);
    package.package = true;
    let mut realm = Realm::with_listings([listing(1, 9, 1, 5, 10), package]);
    enter(&mut realm, 0, 1, 1);
    enter(&mut realm, 1, 2, 2);
    enter(&mut realm, 0, 9, 1);
    let first = reserve(&mut realm, 0, 1, op(BazaarOpKind::Buy, 1, 1, 2, 10));
    let (op_id, decided) = reserved(&first);
    assert_eq!(
        decided.write,
        RealmWrite::BazaarBuy {
            listing: 1,
            version: 1,
            amount: 2,
            gold: 20
        }
    );
    assert_eq!(decided.item.as_ref().unwrap().left(), 5, "the listing as reserved");
    let second = reserve(&mut realm, 1, 2, op(BazaarOpKind::Buy, 2, 1, 1, 10));
    assert_eq!(refused(&second), Some(Refusal::Taken));
    // The claim waits for the buy too.
    assert_eq!(
        refused(&reserve(&mut realm, 0, 9, op(BazaarOpKind::Claim, 9, 1, 0, 0))),
        Some(Refusal::Taken)
    );
    // Stored: the seller (online on shard 0) is told; the listing has three left.
    let out = realm.handle(
        RealmInbound::WriteDone {
            op: op_id,
            result: WriteResult::Stored,
        },
        Tick(2),
    );
    assert_eq!(
        out,
        [RealmOutbound::ToShard {
            shard: 0,
            answer: RealmAnswer::Bazaar(BazaarAnswer::Sold {
                seller: CharacterId::new(9),
                listing: 1,
                vnum: 1,
                amount: 2
            })
        }]
    );
    let after = realm.bazaar().get(1).unwrap();
    assert_eq!((after.left(), after.gold_held, after.version), (3, 20, 2));
    for (buy, why) in [
        (op(BazaarOpKind::Buy, 2, 1, 1, 11), Refusal::Changed),
        (op(BazaarOpKind::Buy, 2, 1, 4, 10), Refusal::Changed),
        (op(BazaarOpKind::Buy, 2, 2, 4, 10), Refusal::Changed),
        (op(BazaarOpKind::Buy, 2, 77, 1, 10), Refusal::Changed),
        (op(BazaarOpKind::Buy, 9, 1, 1, 10), Refusal::Forbidden),
    ] {
        let character = buy.character.get();
        let shard = if character == 2 { 1 } else { 0 };
        assert_eq!(
            refused(&reserve(&mut realm, shard, character, buy.clone())),
            Some(why),
            "{buy:?}"
        );
    }
    // The package whole is fine.
    reserved(&reserve(&mut realm, 1, 2, op(BazaarOpKind::Buy, 2, 2, 5, 10)));
}

/// A claim locks the listing against buyers; given up (the seller's inventory was full), the lock is released and the
/// listing is unchanged.
#[test]
fn a_claim_and_a_buy_exclude_each_other() {
    let mut realm = Realm::with_listings([listing(1, 9, 1, 5, 10)]);
    enter(&mut realm, 0, 9, 1);
    enter(&mut realm, 1, 2, 2);
    let (op_id, claim) = reserved(&reserve(&mut realm, 0, 9, op(BazaarOpKind::Claim, 9, 1, 0, 0)));
    assert_eq!(
        claim.write,
        RealmWrite::BazaarClaim {
            listing: 1,
            seller: CharacterId::new(9),
            version: 1
        }
    );
    assert_eq!(
        refused(&reserve(&mut realm, 1, 2, op(BazaarOpKind::Buy, 2, 1, 1, 10))),
        Some(Refusal::Taken)
    );
    realm.handle(
        RealmInbound::WriteDone {
            op: op_id,
            result: WriteResult::Abandoned,
        },
        Tick(2),
    );
    assert!(realm.reservations().is_empty());
    assert_eq!(realm.bazaar().get(1).unwrap().version, 1);
    // Someone else's claim, a change after a sale: forbidden.
    assert_eq!(
        refused(&reserve(&mut realm, 1, 2, op(BazaarOpKind::Claim, 2, 1, 0, 0))),
        Some(Refusal::Forbidden)
    );
    let (op_id, _) = reserved(&reserve(&mut realm, 1, 2, op(BazaarOpKind::Buy, 2, 1, 1, 10)));
    realm.handle(
        RealmInbound::WriteDone {
            op: op_id,
            result: WriteResult::Stored,
        },
        Tick(3),
    );
    assert_eq!(
        refused(&reserve(&mut realm, 0, 9, op(BazaarOpKind::Modify, 9, 1, 0, 20))),
        Some(Refusal::Forbidden)
    );
    // The claim, stored: the listing is gone.
    let (op_id, _) = reserved(&reserve(&mut realm, 0, 9, op(BazaarOpKind::Claim, 9, 1, 0, 0)));
    realm.handle(
        RealmInbound::WriteDone {
            op: op_id,
            result: WriteResult::Stored,
        },
        Tick(4),
    );
    assert!(realm.bazaar().is_empty());
}

/// A new listing counts the seller's listings and those it reserved; a price change answers the seller's own listings
/// once stored.
#[test]
fn listings_count_what_is_reserved_and_a_price_change_lists_again() {
    let mut realm = Realm::with_listings([listing(1, 9, 1, 5, 10)]);
    enter(&mut realm, 0, 9, 1);
    let new = |id| BazaarOp {
        item: Some(Box::new(listing(id, 9, 2, 1, 50))),
        ..op(BazaarOpKind::List, 9, id, 1, 50)
    };
    let (op_id, decided) = reserved(&reserve(&mut realm, 0, 9, new(2)));
    assert!(matches!(&decided.write, RealmWrite::BazaarList(l) if l.id == 2));
    assert_eq!(
        refused(&reserve(&mut realm, 0, 9, new(3))),
        Some(Refusal::Limit),
        "one listed and one reserved: the most is two"
    );
    realm.handle(
        RealmInbound::WriteDone {
            op: op_id,
            result: WriteResult::Stored,
        },
        Tick(2),
    );
    assert_eq!(realm.bazaar().count_of(CharacterId::new(9)), 2);
    let (op_id, _) = reserved(&reserve(&mut realm, 0, 9, op(BazaarOpKind::Modify, 9, 2, 0, 75)));
    let out = realm.handle(
        RealmInbound::WriteDone {
            op: op_id,
            result: WriteResult::Stored,
        },
        Tick(3),
    );
    let [
        RealmOutbound::ToShard {
            shard: 0,
            answer: RealmAnswer::Bazaar(BazaarAnswer::Mine { listings, page: 0, .. }),
        },
    ] = out.as_slice()
    else {
        panic!("the seller's listings: {out:?}");
    };
    assert_eq!((listings[0].id, listings[0].price, listings[0].version), (2, 75, 2));
}

/// Review R1-13: a search reads one category's listings when it names one and selects only its page's window; every
/// page is still the slice of one global sort (ties by number), in every order, across categories and statuses.
#[test]
fn a_page_is_the_slice_of_the_global_sort() {
    let mut seed = 0x2545_f491_u64;
    let mut next = |below: u64| {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) % below
    };
    let listings: Vec<Listing> = (1..=200)
        .map(|id| {
            let mut l = listing(
                id,
                1 + next(5),
                1 + u32::try_from(next(4)).unwrap(),
                1 + next(9) as u16,
                1 + next(30),
            );
            l.keys.category = [9, 10, 4][usize::try_from(next(3)).unwrap()];
            if next(10) == 0 {
                l.expires_at = NOW - 1;
            }
            l
        })
        .collect();
    let realm = Realm::with_listings(listings.clone());
    for category in [0, 9, 10, 4, 7] {
        for order in 0..4 {
            let mut all: Vec<&Listing> = listings
                .iter()
                .filter(|l| l.status(NOW) == ListingStatus::ForSale && (category == 0 || l.keys.category == category))
                .collect();
            all.sort_by(|a, b| {
                let key = match order {
                    1 => b.price.cmp(&a.price),
                    2 => a.left().cmp(&b.left()),
                    3 => b.left().cmp(&a.left()),
                    _ => a.price.cmp(&b.price),
                };
                key.then(a.id.cmp(&b.id))
            });
            for page in 0..12u16 {
                let query = SearchQuery {
                    page,
                    page_size: 7,
                    category,
                    order,
                    ..SearchQuery::default()
                };
                let want: Vec<u64> = all.iter().skip(usize::from(page) * 7).take(7).map(|l| l.id).collect();
                assert_eq!(
                    ids(&realm.bazaar().search(&query, NOW)),
                    want,
                    "category {category} order {order} page {page}"
                );
            }
        }
    }
}

/// Review R1-10: a content change that moves an item to another category moves its live listings there (the
/// search finds them under their new keys only), and a listing reserved meanwhile is stored with its new keys.
#[test]
fn a_reindex_moves_live_and_reserved_listings_to_their_new_keys() {
    let mut realm = Realm::with_listings([listing(1, 9, 1, 5, 10), listing(2, 9, 2, 5, 10)]);
    enter(&mut realm, 0, 8, 1);
    let new = BazaarOp {
        item: Some(Box::new(listing(3, 8, 1, 1, 50))),
        ..op(BazaarOpKind::List, 8, 3, 1, 50)
    };
    let (op_id, _) = reserved(&reserve(&mut realm, 0, 8, new));
    let moved = SearchKeys {
        category: 4,
        subs: [2, 0],
        ..SearchKeys::default()
    };
    let in_category = |realm: &Realm, category: u8| {
        let query = SearchQuery {
            category,
            page_size: 30,
            ..SearchQuery::default()
        };
        ids(&realm.bazaar().search(&query, NOW))
    };
    assert_eq!(in_category(&realm, 9), [1, 2]);
    realm.handle(
        RealmInbound::ReindexBazaar {
            keys: Box::new([(1, moved), (3, moved), (99, moved)]),
        },
        Tick(2),
    );
    assert_eq!(in_category(&realm, 9), [2], "moved out of its old category");
    assert_eq!(in_category(&realm, 4), [1]);
    realm.handle(
        RealmInbound::WriteDone {
            op: op_id,
            result: WriteResult::Stored,
        },
        Tick(3),
    );
    assert_eq!(
        realm.bazaar().get(3).map(|l| l.keys),
        Some(moved),
        "stored with its new keys"
    );
    assert_eq!(in_category(&realm, 4), [1, 3]);
}

#[test]
fn requests_that_reserve_nothing_answer_the_shard_that_asked() {
    let mut realm = Realm::with_listings([listing(1, 9, 1, 5, 10)]);
    let ask = |realm: &mut Realm, request| {
        let out = realm.handle(
            RealmInbound::Request {
                shard: 3,
                request: RealmRequest::Bazaar(request),
            },
            Tick(1),
        );
        let [
            RealmOutbound::ToShard {
                shard: 3,
                answer: RealmAnswer::Bazaar(answer),
            },
        ] = out.as_slice()
        else {
            panic!("{out:?}");
        };
        answer.clone()
    };
    let BazaarAnswer::Quote { listing, .. } = ask(
        &mut realm,
        BazaarRequest::Quote {
            character: CharacterId::new(8),
            listing: 1,
            price: 5,
        },
    ) else {
        panic!()
    };
    assert!(listing.is_none(), "not the asker's");
    let BazaarAnswer::Search { listings, .. } = ask(
        &mut realm,
        BazaarRequest::Search {
            character: CharacterId::new(8),
            now: NOW,
            query: Box::new(query(0, 0)),
        },
    ) else {
        panic!()
    };
    assert_eq!(ids(&listings), [1]);
}

#[test]
fn every_bazaar_message_reads_back_from_its_text() {
    let mut odd = listing(5, 9, 4012, 3, 2_500_000);
    odd.seller_name = "A name, with: odd=chars+".into();
    odd.item = "id=50 vnum=4012 amount=3 lines=1 shell=5,c:1:20".into();
    assert_eq!(listing_of(&listing_text(&odd)), Some(odd.clone()));
    let op = BazaarOp {
        item: Some(Box::new(odd.clone())),
        source: Some(realm::ListSource {
            pocket: ids::Pocket::Etc,
            slot: 17,
            item: ItemInstanceId::new(49),
            fee: 500,
        }),
        write: RealmWrite::BazaarList(Box::new(odd.clone())),
        ..op(BazaarOpKind::List, 9, 5, 3, 2_500_000)
    };
    let inbound = [
        RealmInbound::Request {
            shard: 1,
            request: RealmRequest::Reserve {
                character: CharacterId::new(9),
                op: RealmOp::Bazaar(Box::new(op.clone())),
            },
        },
        RealmInbound::Request {
            shard: 1,
            request: RealmRequest::Bazaar(BazaarRequest::Search {
                character: CharacterId::new(9),
                now: NOW,
                query: Box::new(SearchQuery {
                    vnums: Box::new([1, 2]),
                    ..query(3, 4)
                }),
            }),
        },
        RealmInbound::Request {
            shard: 1,
            request: RealmRequest::Bazaar(BazaarRequest::Mine {
                character: CharacterId::new(9),
                now: NOW,
                page: 1,
                filter: 3,
                page_size: 30,
            }),
        },
        RealmInbound::ReindexBazaar {
            keys: Box::new([
                (
                    5,
                    SearchKeys {
                        category: 2,
                        subs: [3, 4],
                        level: 5,
                        rarity: 6,
                        upgrade: 7,
                    },
                ),
                (6, SearchKeys::default()),
            ]),
        },
        RealmInbound::ReindexBazaar { keys: Box::new([]) },
    ];
    for message in inbound {
        assert_eq!(
            inbound_of(&inbound_text(&message)),
            Some(message.clone()),
            "{message:?}"
        );
    }
    let answers = [
        RealmAnswer::Bazaar(BazaarAnswer::Search {
            character: CharacterId::new(9),
            page: 2,
            now: NOW,
            listings: Box::new([odd.clone(), listing(6, 9, 1, 1, 1)]),
        }),
        RealmAnswer::Bazaar(BazaarAnswer::Mine {
            character: CharacterId::new(9),
            page: 0,
            now: NOW,
            listings: Box::new([]),
        }),
        RealmAnswer::Bazaar(BazaarAnswer::Quote {
            character: CharacterId::new(9),
            price: 7,
            listing: Some(Box::new(odd)),
        }),
        RealmAnswer::Bazaar(BazaarAnswer::Sold {
            seller: CharacterId::new(9),
            listing: 5,
            vnum: 4012,
            amount: 2,
        }),
        RealmAnswer::Refused {
            character: CharacterId::new(9),
            kind: realm::RealmAnswerKind::BazaarBuy,
            why: Refusal::Changed,
        },
        RealmAnswer::Reserved {
            character: CharacterId::new(9),
            op_id: realm::RealmOpId(4),
            op: RealmOp::Bazaar(Box::new(BazaarOp {
                write: RealmWrite::BazaarMod {
                    listing: 5,
                    seller: CharacterId::new(9),
                    version: 3,
                    price: 9,
                },
                ..op.clone()
            })),
        },
    ];
    for answer in answers {
        assert_eq!(answer_of(&answer_text(&answer)), Some(answer.clone()), "{answer:?}");
    }
}

/// The realm's recording carries the listings and replays a buy race the same way.
#[test]
fn a_recording_carries_the_listings_and_replays() {
    let mut realm = Realm::with_listings([listing(1, 9, 1, 5, 10)]);
    enter(&mut realm, 0, 1, 1);
    enter(&mut realm, 1, 2, 2);
    realm.start_recording();
    let (op_id, _) = reserved(&reserve(&mut realm, 0, 1, op(BazaarOpKind::Buy, 1, 1, 2, 10)));
    reserve(&mut realm, 1, 2, op(BazaarOpKind::Buy, 2, 1, 1, 10));
    realm.handle(
        RealmInbound::WriteDone {
            op: op_id,
            result: WriteResult::Stored,
        },
        Tick(3),
    );
    let recording = realm.stop_recording().unwrap();
    let text = recording.to_text();
    assert!(text.contains("\nlisting 1,9,"), "{text}");
    let read = RealmRecording::from_text(&text).unwrap();
    assert_eq!(read, recording);
    read.replay().unwrap();
}
