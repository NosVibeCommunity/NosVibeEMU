//! Picking up a drop larger than its item's stack limit (`docs/spec/items/inventory.md` §6): made in parts of a stack
//! while the pocket has room, the rest left on the ground.

use crate::support::{hero, item, items_of, login, vnum};
use game_api::items::ItemPlace;
use game_api::{Ctx, NewGroundItem, PacketError, PlayerKey, Registrar};
use ids::{ItemVnum, Pocket};
use std::sync::Arc;
use testkit::sim::{SessionId, SimConfig, Simulator};

/// A special item that stacks by 10 (synthetic item 900).
const TEN_STACK: ItemVnum = ItemVnum::new(900);

/// `ground <vnum> <amount>`: lays an item for anyone on the player's cell.
fn ground(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let mut words = line.split(' ').skip(1);
    let vnum = words.next().and_then(|w| w.parse().ok()).ok_or(PacketError::NotNow)?;
    let amount = words.next().and_then(|w| w.parse().ok()).ok_or(PacketError::NotNow)?;
    let at = ctx
        .player(player)
        .and_then(game_api::Player::location)
        .ok_or(PacketError::NotNow)?;
    let new = NewGroundItem {
        vnum: ItemVnum::new(vnum),
        amount,
        cell: at.cell,
        owner: None,
        dropped_by: None,
    };
    ctx.drop_ground_item(at.instance, new)
        .map_err(|_| PacketError::NotNow)?;
    Ok(())
}

/// Hero1 entered with `free` free slots in its main pocket (the others hold a pebble each), on a simulator with the
/// `ground` packet.
fn entered_with_free_slots(free: u8) -> (Simulator, SessionId) {
    let items = (0..content::POCKET_SLOTS - free)
        .map(|slot| {
            (
                ItemPlace::Pocket(Pocket::Main, slot),
                item(u64::from(slot), vnum::PEBBLE, 1),
            )
        })
        .collect();
    entered_holding(items)
}

/// Hero1 entered holding `items`, on a simulator with the `ground` packet.
fn entered_holding(items: Vec<(ItemPlace, game_api::items::ItemInstance)>) -> (Simulator, SessionId) {
    let test: game_api::Register = |r: &mut Registrar<'_>| r.packet("ground", ground);
    let registry = testkit::probe::registry(&[("test", test)]).expect("the game and the test system register");
    let mut sim = Simulator::new(crate::support::content(), Arc::new(registry), &SimConfig::default());
    sim.store_mut().insert(hero(1, items));
    let session = sim.enter(login(1)).expect("the character enters");
    sim.received(session).expect("the session is open");
    (sim, session)
}

/// The client ID and amount of each item on the ground of the hero's instance.
fn on_the_ground(sim: &Simulator) -> Vec<(u32, u32)> {
    let world = sim.shard(0).expect("one shard").world();
    world
        .instances()
        .flat_map(|(instance, _)| world.ground_items(instance))
        .map(|(_, item)| (item.client_id().get(), item.amount))
        .collect()
}

/// The amounts of item 900 in the hero's pockets, in slot order.
fn stacks(sim: &Simulator) -> Vec<u16> {
    items_of(sim, 1)
        .into_iter()
        .filter(|&(_, vnum, _)| vnum == TEN_STACK)
        .map(|(_, _, amount)| amount)
        .collect()
}

/// 25 of an item stacking by 10, with room: three slots (10, 10, 5), the drop gone (`get`), "x25" said.
#[test]
fn a_drop_above_its_stack_fills_as_many_slots_as_it_needs() {
    let (mut sim, hero) = entered_with_free_slots(5);
    sim.send(hero, &["ground 900 25"]).unwrap();
    let [(id, 25)] = on_the_ground(&sim)[..] else {
        panic!("{:?}", on_the_ground(&sim));
    };
    sim.received(hero).unwrap();
    sim.send(hero, &[&format!("get 1 1 {id}")]).unwrap();
    let lines = sim.received(hero).unwrap();
    assert_eq!(stacks(&sim), [10, 10, 5]);
    assert!(on_the_ground(&sim).is_empty());
    assert!(lines.contains(&format!("get 1 1 {id} 0")), "{lines:?}");
    assert!(lines.iter().any(|line| line.ends_with(" x25")), "{lines:?}");
}

/// 25 of an item stacking by 10 with two free slots: 20 taken, 5 left on the ground (no `get`), "x20" said.
#[test]
fn what_does_not_fit_stays_on_the_ground() {
    let (mut sim, hero) = entered_with_free_slots(2);
    sim.send(hero, &["ground 900 25"]).unwrap();
    let [(id, 25)] = on_the_ground(&sim)[..] else {
        panic!("{:?}", on_the_ground(&sim));
    };
    sim.received(hero).unwrap();
    sim.send(hero, &[&format!("get 1 1 {id}")]).unwrap();
    let lines = sim.received(hero).unwrap();
    assert_eq!(stacks(&sim), [10, 10]);
    assert_eq!(on_the_ground(&sim), [(id, 5)]);
    assert!(!lines.iter().any(|line| line.starts_with("get ")), "{lines:?}");
    assert!(lines.iter().any(|line| line.ends_with(" x20")), "{lines:?}");
}

/// 25 of an item stacking by 10, one free slot and a stack of 8 of it after that slot (PR #14, D2): the stack is
/// topped up to 10 and the free slot takes 10, so 12 are taken and 13 stay on the ground.
#[test]
fn a_drop_tops_up_its_stacks_before_filling_free_slots() {
    let last = content::POCKET_SLOTS - 1;
    let mut items: Vec<_> = (0..last - 1)
        .map(|slot| {
            (
                ItemPlace::Pocket(Pocket::Main, slot),
                item(u64::from(slot), vnum::PEBBLE, 1),
            )
        })
        .collect();
    items.push((ItemPlace::Pocket(Pocket::Main, last), item(1_000, TEN_STACK, 8)));
    let (mut sim, hero) = entered_holding(items);
    sim.send(hero, &["ground 900 25"]).unwrap();
    let [(id, 25)] = on_the_ground(&sim)[..] else {
        panic!("{:?}", on_the_ground(&sim));
    };
    sim.received(hero).unwrap();
    sim.send(hero, &[&format!("get 1 1 {id}")]).unwrap();
    let lines = sim.received(hero).unwrap();
    assert_eq!(stacks(&sim), [10, 10], "the free slot, then the topped-up stack");
    assert_eq!(on_the_ground(&sim), [(id, 13)]);
    assert!(lines.iter().any(|line| line.ends_with(" x12")), "{lines:?}");
}

/// Gold picked up while a durable answer is held is refused before the coins leave the ground: the held answer's
/// `gold` (the balance before the pickup) would overwrite the balance shown (council P7A N4). Released, it is taken.
#[test]
fn gold_waits_on_the_ground_while_an_answer_is_held() {
    let (mut sim, hero) = entered_holding(Vec::new());
    let gold = content::GOLD_ITEM;
    sim.send(hero, &[&format!("ground {gold} 100")]).unwrap();
    let [(id, 100)] = on_the_ground(&sim)[..] else {
        panic!("{:?}", on_the_ground(&sim));
    };
    sim.store_mut().fail_next(1);
    sim.command(
        ids::ChannelId::new(1),
        "economy.attempt",
        "delta=10 player=Hero1",
        testkit::sim::CommandCaller::Operator,
    )
    .unwrap()
    .unwrap();
    sim.received(hero).unwrap();
    sim.send(hero, &[&format!("get 1 1 {id}")]).unwrap();
    let lines = sim.received(hero).unwrap();
    assert!(
        lines
            .iter()
            .any(|line| line.ends_with("Your last action is still being saved. Try again in a moment.")),
        "{lines:?}"
    );
    assert!(!lines.iter().any(|line| line.starts_with("gold ")), "{lines:?}");
    assert_eq!(on_the_ground(&sim), [(id, 100)]);
    // The retry stores it: the answer's `gold`, then the pickup's.
    sim.advance(10_000).unwrap();
    let lines = sim.received(hero).unwrap();
    assert!(lines.contains(&"gold 10 0".to_owned()), "{lines:?}");
    sim.send(hero, &[&format!("get 1 1 {id}")]).unwrap();
    let lines = sim.received(hero).unwrap();
    assert!(lines.contains(&"gold 110 0".to_owned()), "{lines:?}");
}
