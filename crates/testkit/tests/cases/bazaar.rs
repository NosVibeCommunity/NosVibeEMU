//! NosBazaar's reserved operations against what changed meanwhile (`docs/spec/bazaar/bazaar.md` §3, §5; review R1-3,
//! R1-4): the lines a client sends in one batch are handled in one step, before the realm answers the first, so a
//! batch puts a change between a request and its reservation. The flows themselves are the scenarios'
//! (`scenarios/bazaar/`).

use content::CellPos;
use game_api::ProgressRecord;
use ids::{AccountId, ChannelId, CharacterId, Class, Gender, HairColor, HairStyle, MapId};
use std::path::Path;
use std::sync::Arc;
use testkit::sim::{CharacterRecord, CommandCaller, Login, Region, Role, SimConfig, Simulator};
use world::SessionId;

const CHANNEL: ChannelId = ChannelId::new(1);
const OFFER_UPDATED: &str = "info The offer has been updated. The purchase has been aborted.";

fn simulator() -> Simulator {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../synthetic-content");
    let content = Arc::new(content::load(&root).unwrap());
    Simulator::with_game(content, SimConfig::default()).expect("the game registers")
}

/// A character at NosBazaar's NPC (map 7) with gold, in the world.
fn enter(sim: &mut Simulator, id: u64, name: &str) -> SessionId {
    sim.store_mut().insert(CharacterRecord {
        id: CharacterId::new(id),
        name: name.into(),
        class: Class::Adventurer,
        gender: Gender::Female,
        hair_style: HairStyle::new(0),
        hair_color: HairColor::new(0),
        level: 10,
        job_level: 1,
        hero_level: 0,
        hp: 1_000,
        mp: 100,
        map: MapId::new(7),
        cell: CellPos { x: 9, y: 3 },
        items: Box::default(),
        progress: Box::new(ProgressRecord::default()),
        save_version: 1,
    });
    let session = sim
        .enter(Login {
            account: AccountId::new(id),
            role: Role::GameMaster,
            character: CharacterId::new(id),
            channel: CHANNEL,
            region: Region::English,
        })
        .unwrap();
    command(sim, "player.gold", &format!("amount=10000 player={name}"));
    sim.advance(60_000).unwrap();
    session
}

fn command(sim: &mut Simulator, name: &str, args: &str) -> String {
    sim.command(CHANNEL, name, args, CommandCaller::Operator)
        .unwrap()
        .unwrap_or_else(|e| panic!("{name} {args}: {e}"))
}

/// What the client received since the last look, the lines starting with `header`.
fn lines(sim: &mut Simulator, session: SessionId, header: &str) -> Vec<String> {
    sim.received(session)
        .unwrap()
        .into_iter()
        .filter(|line| line.split(' ').next() == Some(header))
        .collect()
}

fn audits_clean(sim: &mut Simulator, name: &str) {
    let audit = sim.store_mut().audit(name).expect("stored");
    assert!(audit.mismatch.is_none(), "{audit:?}");
    let realm = sim.store_mut().audit_realm();
    assert!(realm.mismatch.is_none(), "{realm:?}");
}

/// Review R1-3: a weapon listed, then worn in the same batch, is not listed (the reserved handler finds no item at
/// the place the seller chose; before, it found the worn weapon by its number and took it off her); a whole stack
/// that grew in the same batch gives the listing its amount and keeps the rest under a new number.
#[test]
fn a_listing_takes_only_the_item_at_the_place_chosen() {
    let mut sim = simulator();
    let ada = enter(&mut sim, 1, "Ada");
    command(&mut sim, "item.create", "vnum=1 amount=1 player=Ada");
    command(&mut sim, "item.create", "vnum=1200 amount=9 player=Ada");
    sim.send(ada, &["n_run 60 0 2 3"]).unwrap();
    sim.received(ada).unwrap();

    sim.send(ada, &["c_reg 0 0 0 0 0 1 0 1 100 500 0", "wear 0 0"]).unwrap();
    let received = sim.received(ada).unwrap();
    assert!(received.iter().any(|line| line == OFFER_UPDATED), "{received:?}");
    assert!(!received.iter().any(|line| line.starts_with("rc_reg")), "{received:?}");
    let worn = command(&mut sim, "player.items", "player=Ada");
    assert!(worn.contains("\"vnum\":1,"), "still hers: {worn}");
    audits_clean(&mut sim, "Ada");

    // Six and three in two slots; six listed whole, the three merged onto them in the same batch.
    sim.advance(1_000).unwrap();
    sim.send(ada, &["mvi 2 0 3 1"]).unwrap();
    sim.received(ada).unwrap();
    sim.send(ada, &["c_reg 0 2 0 0 0 1 0 6 100 500 0", "mvi 2 1 3 0"])
        .unwrap();
    assert_eq!(lines(&mut sim, ada, "rc_reg"), ["rc_reg 1"]);
    let world = sim.shard(0).unwrap().world();
    let p = world
        .player(world.player_by_character(CharacterId::new(1)).unwrap())
        .unwrap();
    let kept = p
        .items()
        .get(world::items::ItemPlace::Pocket(ids::Pocket::Etc, 0))
        .expect("the rest stays");
    assert_eq!(kept.amount, 3, "nine less the six listed");
    let listing = sim.realm().bazaar().iter().next().expect("listed").clone();
    assert_eq!(listing.amount, 6);
    assert_ne!(
        kept.id, listing.item_id,
        "the listed number left; the rest has a new one"
    );
    audits_clean(&mut sim, "Ada");
}

/// Review R1-4: a trade accepted after a listing was asked for, before the realm answered, closes the window: the
/// listing is not made (nothing leaves the inventory mid-trade).
#[test]
fn a_trade_opened_meanwhile_stops_a_listing() {
    let mut sim = simulator();
    let ada = enter(&mut sim, 1, "Ada");
    let bo = enter(&mut sim, 2, "Bo");
    command(&mut sim, "item.create", "vnum=1200 amount=5 player=Ada");
    sim.send(ada, &["n_run 60 0 2 3"]).unwrap();
    sim.send(bo, &["req_exc 1 1"]).unwrap();
    sim.received(ada).unwrap();
    sim.send(ada, &["c_reg 0 2 0 0 0 1 0 5 100 500 0", "req_exc^2^2"])
        .unwrap();
    let received = sim.received(ada).unwrap();
    assert!(
        received.iter().any(|line| line.starts_with("exc_list")),
        "the trade opened: {received:?}"
    );
    assert!(!received.iter().any(|line| line.starts_with("rc_reg")), "{received:?}");
    assert!(
        received
            .iter()
            .any(|line| line == "info The NosBazaar is busy. Try again."),
        "{received:?}"
    );
    assert_eq!(sim.realm().bazaar().len(), 0);
    let gold = sim.shard(0).unwrap().world();
    let p = gold
        .player(gold.player_by_character(CharacterId::new(1)).unwrap())
        .unwrap();
    assert_eq!(p.progress().gold(), 10_000, "no fee paid");
    audits_clean(&mut sim, "Ada");
}

/// Review R1-4: a purchase, a claim and a price change reserved after a trade opened (accepted in the same batch) are
/// abandoned: no gold and no item moves mid-trade, and the client's window hears its refusal.
#[test]
fn a_trade_opened_meanwhile_stops_a_purchase_a_claim_and_a_price_change() {
    let mut sim = simulator();
    let ada = enter(&mut sim, 1, "Ada");
    let bo = enter(&mut sim, 2, "Bo");
    command(&mut sim, "item.create", "vnum=1200 amount=5 player=Ada");
    for session in [ada, bo] {
        sim.send(session, &["n_run 60 0 2 3"]).unwrap();
    }
    sim.send(ada, &["c_reg 0 2 0 0 0 1 0 5 100 500 0"]).unwrap();
    assert_eq!(lines(&mut sim, ada, "rc_reg"), ["rc_reg 1"]);
    let listing = sim.realm().bazaar().iter().next().expect("listed").id;
    let gold = |sim: &Simulator, id: u64| {
        let world = sim.shard(0).unwrap().world();
        world
            .player(world.player_by_character(CharacterId::new(id)).unwrap())
            .unwrap()
            .progress()
            .gold()
    };
    let (ada_gold, bo_gold) = (gold(&sim, 1), gold(&sim, 2));

    // Bo buys as he accepts Ada's trade request.
    sim.send(ada, &["req_exc 1 2"]).unwrap();
    sim.send(bo, &[&format!("c_buy {listing} 1200 1 100"), "req_exc^2^1"])
        .unwrap();
    assert_eq!(lines(&mut sim, bo, "rc_buy"), ["rc_buy 0 0  0 0 0 0 0"]);
    assert_eq!(gold(&sim, 2), bo_gold);
    sim.send(bo, &["req_exc 4"]).unwrap();

    // Ada claims, then changes the price, each as she accepts Bo's trade request.
    for (line, header) in [
        (format!("c_scalc {listing} 1200 5 5 100"), "rc_scalc"),
        (format!("c_mod {listing} 1200 5 200 1"), "gold"),
    ] {
        sim.advance(1_000).unwrap();
        sim.send(ada, &["n_run 60 0 2 3"]).unwrap();
        sim.send(bo, &["req_exc 1 1"]).unwrap();
        sim.received(ada).unwrap();
        sim.send(ada, &[&line, "req_exc^2^2"]).unwrap();
        let answered = lines(&mut sim, ada, header);
        if header == "rc_scalc" {
            assert_eq!(answered, ["rc_scalc 0 -1 -1 -1 -1 -1 "]);
        } else {
            assert!(answered.is_empty(), "no fee: {answered:?}");
        }
        sim.send(ada, &["req_exc 4"]).unwrap();
    }
    assert_eq!(gold(&sim, 1), ada_gold, "nothing paid, nothing claimed");
    let left = sim.realm().bazaar().get(listing).expect("still listed");
    assert_eq!((left.sold, left.price), (0, 100));
    audits_clean(&mut sim, "Ada");
    audits_clean(&mut sim, "Bo");
}

/// Fills the player's etc pocket with stacks of 1200 (one of `first`, then one each), all of the same values.
fn fill_etc(sim: &mut Simulator, session: SessionId, name: &str, first: u16) {
    let total = first + u16::from(world::items::POCKET_SLOTS) - 1;
    command(sim, "item.create", &format!("vnum=1200 amount={total} player={name}"));
    for slot in 1..world::items::POCKET_SLOTS {
        sim.send(session, &[&format!("mvi 2 0 1 {slot}")]).unwrap();
    }
    sim.received(session).unwrap();
}

/// Review R1-9: a full pocket with an equal stack takes what a purchase or a claim brings onto that stack: the new
/// or returned number arrives, is merged into the stack at once and is gone, and both audits follow it.
#[test]
fn a_full_pocket_takes_a_purchase_and_a_claim_onto_an_equal_stack() {
    let mut sim = simulator();
    let ada = enter(&mut sim, 1, "Ada");
    let bo = enter(&mut sim, 2, "Bo");
    command(&mut sim, "item.create", "vnum=1200 amount=10 player=Ada");
    for session in [ada, bo] {
        sim.send(session, &["n_run 60 0 2 3"]).unwrap();
    }
    sim.send(ada, &["c_reg 0 2 0 0 0 1 0 10 100 500 0"]).unwrap();
    assert_eq!(lines(&mut sim, ada, "rc_reg"), ["rc_reg 1"]);
    let listing = sim.realm().bazaar().iter().next().expect("listed").id;
    // Both pockets full: Bo's of 1200, Ada's too (after the listing took her stack).
    fill_etc(&mut sim, bo, "Bo", 5);
    fill_etc(&mut sim, ada, "Ada", 5);

    sim.send(bo, &[&format!("c_buy {listing} 1200 4 100")]).unwrap();
    assert_eq!(lines(&mut sim, bo, "rc_buy"), ["rc_buy 1 1200 Ada 4 100 0 0 0"]);
    let world = sim.shard(0).unwrap().world();
    let p = world
        .player(world.player_by_character(CharacterId::new(2)).unwrap())
        .unwrap();
    let first = p
        .items()
        .get(world::items::ItemPlace::Pocket(ids::Pocket::Etc, 0))
        .unwrap();
    assert_eq!(first.amount, 9, "onto the first equal stack");
    audits_clean(&mut sim, "Bo");

    sim.advance(1_000).unwrap();
    sim.send(ada, &[&format!("c_scalc {listing} 1200 6 10 100")]).unwrap();
    assert_eq!(lines(&mut sim, ada, "rc_scalc"), ["rc_scalc 1 100 4 10 20 380 1200"]);
    let world = sim.shard(0).unwrap().world();
    let p = world
        .player(world.player_by_character(CharacterId::new(1)).unwrap())
        .unwrap();
    let first = p
        .items()
        .get(world::items::ItemPlace::Pocket(ids::Pocket::Etc, 0))
        .unwrap();
    assert_eq!(first.amount, 11, "the six unsold onto her first stack");
    assert_eq!(sim.realm().bazaar().len(), 0);
    audits_clean(&mut sim, "Ada");
    audits_clean(&mut sim, "Bo");
}

/// Cancelling a pending trade invitation (`req_exc 4`) revokes the inviter's outgoing trade invitation so accepting
/// afterwards does not open a trade, while leaving non-trade invitations intact.
#[test]
fn cancelling_a_trade_invitation_revokes_it() {
    let mut sim = simulator();
    let ada = enter(&mut sim, 1, "Ada");
    let bo = enter(&mut sim, 2, "Bo");
    sim.send(ada, &["pjoin 0 2"]).unwrap();
    sim.send(ada, &["req_exc 1 2"]).unwrap();
    sim.received(ada).unwrap();
    sim.received(bo).unwrap();

    sim.send(ada, &["req_exc 4"]).unwrap();
    sim.send(bo, &["req_exc 2 1"]).unwrap();
    assert!(lines(&mut sim, ada, "exc_list").is_empty());
    assert!(lines(&mut sim, bo, "exc_list").is_empty());

    // The group invitation is untouched and still accepted.
    sim.send(bo, &["pjoin 3 1"]).unwrap();
    assert!(!lines(&mut sim, bo, "pinit").is_empty());
}

/// When a received trade item merges onto an existing stack, the destination stack logs a `Changed` event alongside
/// the incoming item's `Received` and `Destroyed`.
#[test]
fn stacked_trade_logs_destination_stack_growth() {
    let mut sim = simulator();
    let ada = enter(&mut sim, 1, "Ada");
    let bo = enter(&mut sim, 2, "Bo");
    command(&mut sim, "item.create", "vnum=1200 amount=4 player=Ada");
    command(&mut sim, "item.create", "vnum=1200 amount=5 player=Bo");
    sim.send(ada, &["req_exc 1 2"]).unwrap();
    sim.send(bo, &["req_exc 2 1"]).unwrap();
    sim.send(ada, &["exc_list 0 0 2 0 4"]).unwrap();
    sim.send(bo, &["exc_list 0 0"]).unwrap();
    sim.send(ada, &["req_exc 3"]).unwrap();
    sim.send(bo, &["req_exc 3"]).unwrap();
    assert_eq!(lines(&mut sim, bo, "exc_close"), ["exc_close 1"]);
    audits_clean(&mut sim, "Ada");
    audits_clean(&mut sim, "Bo");

    let events: Vec<_> = sim
        .store_mut()
        .item_events(CharacterId::new(2))
        .map(|(_, e)| e.clone())
        .collect();
    let merged = events.iter().any(|e| {
        e.kind == world::items::ItemEventKind::Changed
            && e.amount == 4
            && e.detail
                .as_deref()
                .is_some_and(|d| d.contains("\"added\":4,\"amount\":9"))
    });
    assert!(merged, "expected Changed event for stack merge: {events:?}");
}

/// Listings and reprices whose net payout would exceed the wallet gold cap are refused so proceeds cannot be stranded.
#[test]
fn listing_and_reprice_respect_wallet_gold_cap() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../synthetic-content");
    let base = content::load(&root).unwrap();
    let world_toml = String::from_utf8(base.source().file("world.toml").unwrap().to_vec()).unwrap();
    let mut changes = content::ChangeSet::new();
    changes.write(
        "world.toml",
        world_toml
            .replacen("max_gold = 1_000_000_000", "max_gold = 100_000", 1)
            .into_bytes(),
    );
    let (next, _, _) = content::prepare(&base, changes).unwrap().into_parts();
    let fee_over = next.bazaar_rules().listing_fee(false, 200_000, 1);
    let fee_ok = next.bazaar_rules().listing_fee(false, 50_000, 1);
    let mut sim = Simulator::with_game(Arc::new(next), SimConfig::default()).expect("the game registers");
    let ada = enter(&mut sim, 1, "Ada");
    command(&mut sim, "item.create", "vnum=1200 amount=10 player=Ada");
    sim.send(ada, &["n_run 60 0 2 3"]).unwrap();
    sim.received(ada).unwrap();

    // 10 * 20_000 = 200_000 gross -> 190_000 net (> 100_000 max_gold): refused.
    sim.send(ada, &[&format!("c_reg 0 2 0 0 0 1 0 10 20000 {fee_over} 0")])
        .unwrap();
    let received = sim.received(ada).unwrap();
    assert!(
        received.iter().any(|l| l.starts_with("info ")),
        "expected refusal: {received:?}"
    );
    assert!(lines(&mut sim, ada, "rc_reg").is_empty());

    // 10 * 5_000 = 50_000 gross -> 47_500 net (<= 100_000): accepted.
    sim.advance(3_000).unwrap();
    sim.send(ada, &[&format!("c_reg 0 2 0 0 0 1 0 10 5000 {fee_ok} 0")])
        .unwrap();
    assert_eq!(lines(&mut sim, ada, "rc_reg"), ["rc_reg 1"]);
    let listing = sim.realm().bazaar().iter().next().expect("listed").id;

    // Repricing to 20_000 each (190_000 net > 100_000) is also refused.
    sim.advance(1_000).unwrap();
    sim.send(ada, &[&format!("c_mod {listing} 1200 10 20000 0")]).unwrap();
    let quoted = sim.received(ada).unwrap();
    assert!(
        quoted.iter().any(|l| l.starts_with("info ")),
        "expected reprice refusal: {quoted:?}"
    );
    assert!(!quoted.iter().any(|l| l.starts_with("qna ")), "{quoted:?}");
}
