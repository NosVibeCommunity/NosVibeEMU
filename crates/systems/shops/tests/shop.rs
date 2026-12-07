//! Shops and crafting in the simulator (D135–D137): each rule of `docs/spec/shops/shops.md` and `crafting.md`.

use crate::support::{FAR, Hero, commit, content, exchange, of, player, window};
use game_api::items::ItemPlace;
use game_api::{Standing, WindowKind};
use ids::{CharacterId, ItemVnum, Pocket};

fn held(sim: &testkit::sim::Simulator, vnum: u32) -> u32 {
    player(sim)
        .items()
        .items()
        .filter(|(_, item)| item.vnum == ItemVnum::new(vnum))
        .map(|(_, item)| u32::from(item.amount))
        .sum()
}

#[test]
fn a_tab_lists_its_rows_with_the_tax_and_records_the_window() {
    let (mut sim, session) = Hero::near(0).enter();
    // Rows are numbered across the shop's tabs; equipment `0.<slot>.<item>.<rarity>.<upgrade>.<price>.0.0`, the etc
    // pocket `2.<slot>.<item>.-1.<price>`; the armour at its row's own price.
    assert_eq!(
        exchange(&mut sim, session, "shopping 1 0 2 1"),
        ["n_inv 2 1 0 100 0.0.1.1.2.55.0.0 2.1.1200.-1.10 0.2.12.0.0.120.0.0"]
    );
    assert_eq!(
        window(&sim).map(|w| w.window),
        Some(WindowKind::Shop { tab: 1, tax: 100 })
    );
    // Reputation prices carry no tax.
    assert_eq!(
        exchange(&mut sim, session, "shopping 2 0 2 1"),
        ["n_inv 2 1 0 100 1.3.1243.-1.100 0.4.75.0.0.50.0.0"]
    );
    // The tabs are the shop's: the NPC's dialog names only its sign (`shopping 1`), the client's window sends the tab
    // (council P7A N1). A tab the shop lacks, another entity kind: nothing.
    assert!(exchange(&mut sim, session, "shopping 3 0 2 1").is_empty());
    assert!(exchange(&mut sim, session, "shopping 1 0 1 1").is_empty());
}

/// A miniland shop (4), or a family shop (5) whose tab holds no family upgrade, lists nothing and sells nothing: no
/// item shop (`shops.md` §9, §10; council P7A N10).
#[test]
fn a_miniland_shop_or_a_family_shop_without_upgrades_lists_and_sells_nothing() {
    for menu in [4, 5] {
        let (mut sim, session) = Hero::near(1000).enter();
        let base = content();
        commit(
            &mut sim,
            &base,
            "shops/1.toml",
            "sign = 1\n",
            &format!("sign = 1\nmenu = {menu}\n"),
        );
        sim.received(session).unwrap();
        assert!(
            exchange(&mut sim, session, "shopping 1 0 2 1").is_empty(),
            "menu {menu}"
        );
        assert_eq!(window(&sim), None);
    }
}

/// A window a reload took away is closed: the buy is refused and nothing is listed again (council P7A N9).
#[test]
fn a_buy_after_a_reload_took_the_tab_away_lists_nothing_and_closes_the_window() {
    let (mut sim, session) = Hero::near(1000).enter();
    assert_eq!(of(&exchange(&mut sim, session, "shopping 2 0 2 1"), "n_inv").len(), 1);
    let base = content();
    let text = String::from_utf8(base.source().file("shops/1.toml").unwrap().to_vec()).unwrap();
    let tab_2 = &text[text.find("[[shop.tab]]\ntab = 2").unwrap()..];
    commit(&mut sim, &base, "shops/1.toml", tab_2, "");
    sim.received(session).unwrap();
    assert!(exchange(&mut sim, session, "buy 2 1 3 1").is_empty());
    assert_eq!(window(&sim), None);
    assert_eq!(player(&sim).progress().gold(), 1000);
    // The menu changed to a family shop: the item tab's window closes as well.
    let (mut sim, session) = Hero::near(1000).enter();
    exchange(&mut sim, session, "shopping 1 0 2 1");
    commit(&mut sim, &base, "shops/1.toml", "sign = 1\n", "sign = 1\nmenu = 5\n");
    sim.received(session).unwrap();
    assert!(exchange(&mut sim, session, "buy 2 1 1 1").is_empty());
    assert!(exchange(&mut sim, session, "sell 2 1 0 0 1").is_empty());
    assert_eq!(window(&sim), None);
}

#[test]
fn the_dignity_tax_is_shown_and_charged_alike() {
    let mut hero = Hero::near(1000);
    hero.standing = Standing {
        reputation: 0,
        dignity: -200,
    };
    let (mut sim, session) = hero.enter();
    assert_eq!(
        exchange(&mut sim, session, "shopping 1 0 2 1"),
        ["n_inv 2 1 0 110 0.0.1.1.2.60.0.0 2.1.1200.-1.11 0.2.12.0.0.132.0.0"]
    );
    let lines = exchange(&mut sim, session, "buy 2 1 1 3");
    assert_eq!(of(&lines, "gold"), ["gold 967 0"], "3 × 11");
}

/// A dignity change between the listing and the buy (`player.dignity`) lists the tab again with its tax and spends
/// nothing; the next buy pays the tax shown (PR #18 F5).
#[test]
fn a_dignity_change_since_the_listing_lists_again_before_charging() {
    let (mut sim, session) = Hero::near(1000).enter();
    exchange(&mut sim, session, "shopping 1 0 2 1");
    sim.command(
        ids::ChannelId::new(1),
        "player.dignity",
        "player=Buyer value=-200",
        testkit::sim::CommandCaller::Operator,
    )
    .unwrap()
    .unwrap();
    sim.received(session).unwrap();
    assert_eq!(
        exchange(&mut sim, session, "buy 2 1 1 3"),
        ["n_inv 2 1 0 110 0.0.1.1.2.60.0.0 2.1.1200.-1.11 0.2.12.0.0.132.0.0"]
    );
    assert_eq!(player(&sim).progress().gold(), 1000);
    let lines = exchange(&mut sim, session, "buy 2 1 1 3");
    assert_eq!(of(&lines, "gold"), ["gold 967 0"], "3 × 11");
}

#[test]
fn out_of_reach_nothing_is_listed() {
    let mut hero = Hero::near(0);
    hero.cell = FAR;
    let (mut sim, session) = hero.enter();
    assert!(exchange(&mut sim, session, "shopping 1 0 2 1").is_empty());
    assert_eq!(window(&sim), None);
}

#[test]
fn equipment_is_one_item_charged_once_whatever_the_amount() {
    let (mut sim, session) = Hero::near(1000).enter();
    exchange(&mut sim, session, "shopping 1 0 2 1");
    let lines = exchange(&mut sim, session, "buy 2 1 0 5");
    assert_eq!(of(&lines, "gold"), ["gold 945 0"]);
    assert_eq!(of(&lines, "s_memo"), ["s_memo 1 You bought 1x Practice Sword."]);
    assert_eq!(of(&lines, "ivn"), ["ivn 0 0.1.1.2.0.0"]);
    let (_, sword) = player(&sim).items().items().next().expect("the sword");
    assert_eq!((sword.amount, sword.rarity.get(), sword.upgrade), (1, 1, 2));
    assert!(!sword.bonus.is_none(), "its rarity bonus is rolled");
}

#[test]
fn stacks_buy_up_to_their_stack_size_onto_an_equal_stack() {
    let (mut sim, session) = Hero::near(1000).enter();
    exchange(&mut sim, session, "shopping 1 0 2 1");
    assert_eq!(of(&exchange(&mut sim, session, "buy 2 1 1 3"), "gold"), ["gold 970 0"]);
    assert_eq!(
        of(&exchange(&mut sim, session, "buy 2 1 1 2"), "ivn"),
        ["ivn 2 0.1200.5.0"]
    );
    assert_eq!(held(&sim, 1200), 5);
    // Above the stack size, 0 or below: nothing.
    assert!(exchange(&mut sim, session, "buy 2 1 1 10000").is_empty());
    assert!(exchange(&mut sim, session, "buy 2 1 1 0").is_empty());
    // A slot of another tab than the one listed: nothing.
    assert!(exchange(&mut sim, session, "buy 2 1 3 1").is_empty());
}

#[test]
fn a_buy_needs_the_listing_the_gold_and_the_room() {
    let (mut sim, session) = Hero::near(50).enter();
    // No listing: nothing.
    assert!(exchange(&mut sim, session, "buy 2 1 0 1").is_empty());
    exchange(&mut sim, session, "shopping 1 0 2 1");
    assert_eq!(
        exchange(&mut sim, session, "buy 2 1 0 1"),
        ["s_memo 3 Not enough gold."]
    );
    assert_eq!(player(&sim).progress().gold(), 50);
    assert_eq!(player(&sim).items().items().count(), 0);
}

#[test]
fn a_reputation_item_costs_reputation_rolls_its_rarity_and_is_bound() {
    let mut hero = Hero::near(0);
    hero.standing.reputation = 120;
    let (mut sim, session) = hero.enter();
    exchange(&mut sim, session, "shopping 2 0 2 1");
    let lines = exchange(&mut sim, session, "buy 2 1 4 1");
    assert_eq!(of(&lines, "fd"), ["fd 70 0 0 1"]);
    assert_eq!(of(&lines, "say"), ["say 1 1 11 Reputation decreased: -50!"]);
    assert!(of(&lines, "gold").is_empty(), "no gold changes");
    let (_, weapon) = player(&sim).items().items().next().expect("the weapon");
    assert!((1..=7).contains(&weapon.rarity.get()), "{weapon:?}");
    assert_eq!(weapon.bound, Some(CharacterId::new(1)));
    // 70 left: the stack of 100 is refused.
    assert_eq!(
        exchange(&mut sim, session, "buy 2 1 3 1"),
        ["s_memo 3 Not enough reputation!"]
    );
}

#[test]
fn selling_needs_an_open_item_shop_within_reach() {
    let hero = Hero::near(0).with(ItemPlace::Pocket(Pocket::Etc, 0), 1200, 5);
    let (mut sim, session) = hero.enter();
    // No window open: nothing (the reference sells anywhere).
    assert!(exchange(&mut sim, session, "sell 2 1 2 0 3").is_empty());
    exchange(&mut sim, session, "shopping 1 0 2 1");
    let lines = exchange(&mut sim, session, "sell 2 1 2 0 3");
    // 10 / 20 is 0: at least 1 each.
    assert_eq!(of(&lines, "gold"), ["gold 3 0"]);
    assert_eq!(of(&lines, "s_memo"), ["s_memo 1 Transaction successful"]);
    assert_eq!(of(&lines, "ivn"), ["ivn 2 0.1200.2.0"]);
    // More than the slot holds: nothing; the rest: the slot empties.
    assert!(exchange(&mut sim, session, "sell 2 1 2 0 3").is_empty());
    assert_eq!(
        of(&exchange(&mut sim, session, "sell 2 1 2 0 2"), "ivn"),
        ["ivn 2 0.0.0.0.0"]
    );
    assert_eq!(held(&sim, 1200), 0);
}

#[test]
fn a_sale_past_the_gold_limit_or_of_an_unsellable_item_is_refused() {
    let hero = Hero::near(999_999_999)
        .with(ItemPlace::Pocket(Pocket::Etc, 0), 1244, 1)
        .with(ItemPlace::Pocket(Pocket::Etc, 1), 1245, 1);
    let (mut sim, session) = hero.enter();
    exchange(&mut sim, session, "shopping 1 0 2 1");
    // The sell kind pays its full 40: past 1,000,000,000.
    assert_eq!(
        exchange(&mut sim, session, "sell 2 1 2 0 1"),
        ["s_memo 3 Maximum amount of gold reached!"]
    );
    assert_eq!(
        exchange(&mut sim, session, "sell 2 1 2 1 1"),
        ["s_memo 3 You can only sell tradable items in a private shop."]
    );
    assert_eq!(held(&sim, 1244) + held(&sim, 1245), 2);
}

#[test]
fn an_npcs_crafting_list_answers_its_recipe_and_makes_it() {
    let hero = Hero::near(0).with(ItemPlace::Pocket(Pocket::Main, 0), 1003, 4).with(
        ItemPlace::Pocket(Pocket::Etc, 0),
        1200,
        2,
    );
    let (mut sim, session) = hero.enter();
    assert_eq!(
        exchange(&mut sim, session, "n_run 14 0 2 1"),
        ["wopen 27 0", "m_list 2 8 -100"]
    );
    assert_eq!(window(&sim).map(|w| w.window), Some(WindowKind::Npc { code: 27 }));
    assert_eq!(
        exchange(&mut sim, session, "pdtse 1 8"),
        ["m_list 3 1 1003 3 1200 2 -1"]
    );
    assert_eq!(exchange(&mut sim, session, "pdtse 1 9"), ["m_list 3 0 -1"]);
    let lines = exchange(&mut sim, session, "pdtse 0 8");
    assert_eq!(of(&lines, "pdti"), ["pdti 11 8 1 0 0 0"]);
    assert_eq!(of(&lines, "guri"), ["guri 19 1 1 1324 0"]);
    assert_eq!(held(&sim, 1003), 1);
    assert_eq!(held(&sim, 1200), 0);
    assert_eq!(held(&sim, 8), 1);
    // Without the materials: nothing.
    assert!(exchange(&mut sim, session, "pdtse 0 8").is_empty());
}

#[test]
fn a_producer_item_opens_its_list_and_its_recipe_spends_it() {
    let hero = Hero::near(0).with(ItemPlace::Pocket(Pocket::Main, 0), 1003, 5).with(
        ItemPlace::Pocket(Pocket::Main, 1),
        1242,
        1,
    );
    let (mut sim, session) = hero.enter();
    assert_eq!(
        exchange(&mut sim, session, "u_i 1 1 1 1"),
        ["wopen 28 1 0", "m_list 2 1201"]
    );
    let lines = exchange(&mut sim, session, "pdtse 0 1201");
    assert_eq!(of(&lines, "pdti"), ["pdti 11 1201 2 0 0 0"]);
    assert_eq!(of(&lines, "shop_end"), ["shop_end 0"]);
    assert_eq!((held(&sim, 1003), held(&sim, 1242), held(&sim, 1201)), (0, 0, 2));
    assert_eq!(window(&sim), None);
}

/// A recipe a reload changed since its materials were shown is not made: its materials are shown again and nothing
/// is spent; the next request makes it (PR #18 F6). At an NPC (recipe 1 then takes 2 of 1003) and with a producer
/// item (recipe 2 then takes 4).
#[test]
fn a_recipe_changed_since_it_was_shown_is_shown_again_not_made() {
    let hero = Hero::near(0).with(ItemPlace::Pocket(Pocket::Main, 0), 1003, 5).with(
        ItemPlace::Pocket(Pocket::Etc, 0),
        1200,
        2,
    );
    let (mut sim, session) = hero.enter();
    exchange(&mut sim, session, "n_run 14 0 2 1");
    assert_eq!(
        exchange(&mut sim, session, "pdtse 1 8"),
        ["m_list 3 1 1003 3 1200 2 -1"]
    );
    let changed = commit(
        &mut sim,
        &content(),
        "recipes.toml",
        "{ item = 1003, amount = 3 }",
        "{ item = 1003, amount = 2 }",
    );
    sim.received(session).unwrap();
    assert_eq!(
        exchange(&mut sim, session, "pdtse 0 8"),
        ["m_list 3 1 1003 2 1200 2 -1"]
    );
    assert_eq!((held(&sim, 1003), held(&sim, 1200), held(&sim, 8)), (5, 2, 0));
    let lines = exchange(&mut sim, session, "pdtse 0 8");
    assert_eq!(of(&lines, "pdti"), ["pdti 11 8 1 0 0 0"], "{lines:?}");
    assert_eq!((held(&sim, 1003), held(&sim, 1200)), (3, 0));

    let hero = Hero::near(0).with(ItemPlace::Pocket(Pocket::Main, 0), 1003, 5).with(
        ItemPlace::Pocket(Pocket::Main, 1),
        1242,
        1,
    );
    let (mut sim, session) = hero.enter();
    exchange(&mut sim, session, "u_i 1 1 1 1");
    commit(
        &mut sim,
        &changed,
        "recipes.toml",
        "{ item = 1003, amount = 5 }",
        "{ item = 1003, amount = 4 }",
    );
    sim.received(session).unwrap();
    assert_eq!(
        exchange(&mut sim, session, "pdtse 0 1201"),
        ["m_list 3 2 1003 4 1242 1 -1"]
    );
    assert_eq!((held(&sim, 1003), held(&sim, 1242), held(&sim, 1201)), (5, 1, 0));
    let lines = exchange(&mut sim, session, "pdtse 0 1201");
    assert_eq!(of(&lines, "pdti"), ["pdti 11 1201 2 0 0 0"], "{lines:?}");
    assert_eq!(held(&sim, 1003), 1);
}

/// After a reload, showing one recipe's materials does not let another recipe the reload changed be made unshown:
/// the window records which recipe was shown under which version (PR #18 F9). The NPC offers recipe 1 (item 8) and
/// a recipe 3 (item 1201) added here; a reload changes recipe 3; recipe 1 is shown; crafting 1201 shows its new
/// materials and makes nothing; the next request makes it.
#[test]
fn showing_one_recipe_after_a_reload_does_not_make_another_unshown() {
    let hero = Hero::near(0).with(ItemPlace::Pocket(Pocket::Main, 0), 1003, 5).with(
        ItemPlace::Pocket(Pocket::Etc, 0),
        1200,
        2,
    );
    let (mut sim, session) = hero.enter();
    let two = commit(
        &mut sim,
        &content(),
        "recipes.toml",
        "[[recipe]]\nid = 2",
        "[[recipe]]\nid = 3\nitem = 1201\nnpc = 1\nmaterials = [{ item = 1003, amount = 1 }]\n\n[[recipe]]\nid = 2",
    );
    sim.received(session).unwrap();
    exchange(&mut sim, session, "n_run 14 0 2 1");
    commit(
        &mut sim,
        &two,
        "recipes.toml",
        "materials = [{ item = 1003, amount = 1 }]",
        "materials = [{ item = 1003, amount = 2 }]",
    );
    sim.received(session).unwrap();
    assert_eq!(
        exchange(&mut sim, session, "pdtse 1 8"),
        ["m_list 3 1 1003 3 1200 2 -1"]
    );
    assert_eq!(exchange(&mut sim, session, "pdtse 0 1201"), ["m_list 3 1 1003 2 -1"]);
    assert_eq!((held(&sim, 1003), held(&sim, 1201)), (5, 0));
    let lines = exchange(&mut sim, session, "pdtse 0 1201");
    assert_eq!(of(&lines, "pdti"), ["pdti 11 1201 1 1 0 0"], "{lines:?}");
    assert_eq!((held(&sim, 1003), held(&sim, 1201)), (3, 1));
    // Recipe 1, shown before 1201, is shown again before it is made.
    assert_eq!(
        exchange(&mut sim, session, "pdtse 0 8"),
        ["m_list 3 1 1003 3 1200 2 -1"]
    );
    assert_eq!(held(&sim, 8), 0);
}

/// An NPC's crafting window is usable while the NPC offers crafting: by its dialog's button or by its shop sign's
/// crafting service (13). A reload that takes both away closes it (PR #18 F7).
#[test]
fn a_crafting_window_closes_when_a_reload_takes_its_offer_away() {
    let hero = Hero::near(0).with(ItemPlace::Pocket(Pocket::Main, 0), 1003, 4);
    let (mut sim, session) = hero.enter();
    exchange(&mut sim, session, "n_run 14 0 2 1");
    // The button gone, the sign's crafting service added: still offered.
    let sign_only = commit(
        &mut sim,
        &content(),
        "dialogs.toml",
        "run = [[12, 0], [14, 0]]\nshopping = [1]\n\n[[sign]]\nid = 1\nservices = [1, 2, 4,",
        "run = [[12, 0]]\nshopping = [1]\n\n[[sign]]\nid = 1\nservices = [1, 2, 4, 13,",
    );
    sim.received(session).unwrap();
    assert_eq!(
        exchange(&mut sim, session, "pdtse 1 8"),
        ["m_list 3 1 1003 3 1200 2 -1"]
    );
    // The sign's service gone too: the window closes.
    commit(
        &mut sim,
        &sign_only,
        "dialogs.toml",
        "services = [1, 2, 4, 13,",
        "services = [1, 2, 4,",
    );
    sim.received(session).unwrap();
    assert!(exchange(&mut sim, session, "pdtse 1 8").is_empty());
    assert_eq!(window(&sim), None);
}

/// The result lands where the inventory puts it once the materials are taken: the slots they free come before the
/// result's own stack, so it is a new item there, with a number of its own (council P7A N2: decided before the takes,
/// it landed in slot 0 as item 0, and every later save failed).
#[test]
fn a_craft_result_lands_in_a_slot_its_materials_freed_with_a_number() {
    let hero = Hero::near(0)
        .with(ItemPlace::Pocket(Pocket::Main, 0), 1003, 5)
        .with(ItemPlace::Pocket(Pocket::Main, 1), 1242, 1)
        .with(ItemPlace::Pocket(Pocket::Etc, 0), 1200, 1)
        .with(ItemPlace::Pocket(Pocket::Etc, 1), 1201, 1);
    let (mut sim, session) = hero.enter();
    // Recipe 2 also takes the etc material in front of the result's stack.
    commit(
        &mut sim,
        &content(),
        "recipes.toml",
        "{ item = 1242, amount = 1 }]",
        "{ item = 1242, amount = 1 }, { item = 1200, amount = 1 }]",
    );
    sim.received(session).unwrap();
    exchange(&mut sim, session, "u_i 1 1 1 1");
    let lines = exchange(&mut sim, session, "pdtse 0 1201");
    assert_eq!(of(&lines, "pdti"), ["pdti 11 1201 2 0 0 0"], "{lines:?}");
    let items = player(&sim).items();
    let made = items
        .get(ItemPlace::Pocket(Pocket::Etc, 0))
        .expect("the result in the freed slot");
    assert_eq!((made.vnum, made.amount), (ItemVnum::new(1201), 2));
    assert_ne!(made.id.get(), 0);
    let stack = items.get(ItemPlace::Pocket(Pocket::Etc, 1)).expect("the stack kept");
    assert_eq!(stack.amount, 1);
    assert_ne!(made.id, stack.id);
}

/// A producer item's recipe is made only alive and on a map, as its use is (council P7A N11).
#[test]
fn a_dead_player_crafts_nothing_with_a_producer_item() {
    let hero = Hero::near(0).with(ItemPlace::Pocket(Pocket::Main, 0), 1003, 5).with(
        ItemPlace::Pocket(Pocket::Main, 1),
        1242,
        1,
    );
    let (mut sim, session) = hero.enter();
    exchange(&mut sim, session, "u_i 1 1 1 1");
    sim.command(
        ids::ChannelId::new(1),
        "player.kill",
        "player=Buyer",
        testkit::sim::CommandCaller::Operator,
    )
    .unwrap()
    .unwrap();
    sim.received(session).unwrap();
    assert!(exchange(&mut sim, session, "pdtse 0 1201").is_empty());
    assert_eq!((held(&sim, 1003), held(&sim, 1242), held(&sim, 1201)), (5, 1, 0));
}

fn knows(sim: &testkit::sim::Simulator, skill: u16) -> bool {
    player(sim).progress().knows(ids::SkillVnum::new(skill))
}

#[test]
fn a_skill_shop_lists_and_teaches_in_the_references_order_of_checks() {
    // The field's NPC 2 has client ID 4 (its three monsters come first).
    let (mut sim, session) = Hero::at_teacher(1000, 1).enter();
    assert_eq!(
        exchange(&mut sim, session, "shopping 0 0 2 4"),
        ["n_inv 2 4 0 0 200 1800 1801 1802 1803 1804"]
    );
    // Known already (a base skill); the job level; an upgrade without its base.
    assert_eq!(
        exchange(&mut sim, session, "buy 2 4 200 0"),
        ["say 1 1 10 You have already learnt this skill."]
    );
    assert_eq!(exchange(&mut sim, session, "buy 2 4 1800 0"), ["msg 0 Not enough CP."]);
    let (mut sim, session) = Hero::at_teacher(1000, 4).enter();
    exchange(&mut sim, session, "shopping 0 0 2 4");
    assert_eq!(
        exchange(&mut sim, session, "buy 2 4 1802 0"),
        ["say 1 1 10 You need to learn the basic skill first."]
    );
    let lines = exchange(&mut sim, session, "buy 2 4 1800 0");
    assert_eq!(of(&lines, "msg"), ["msg 0 You learned a new skill!"]);
    assert_eq!(of(&lines, "gold"), ["gold 900 0"]);
    assert_eq!(of(&lines, "ski").len(), 1, "combat lists the skills again");
    assert!(knows(&sim, 1800));
    exchange(&mut sim, session, "buy 2 4 1802 0");
    // An upgrade of the same kind asks first; its Yes replaces the first.
    let lines = exchange(&mut sim, session, "buy 2 4 1803 0");
    assert_eq!(
        lines,
        ["qna #buy^2^4^1803^1 Do you want to replace the current skill upgrade of that type?"]
    );
    exchange(&mut sim, session, "buy 2 4 1803 1");
    assert!(knows(&sim, 1803) && !knows(&sim, 1802));
    // The passive skill needs level 2.
    assert_eq!(
        exchange(&mut sim, session, "buy 2 4 1801 0"),
        ["msg 0 Your level is too low!"]
    );
}

/// The class's basic attack (200) is always known and never stored: its upgrade (1804) can be bought (council P7A N6),
/// and `lev` follows with the class points left (N7: 8 at job level 4, less its 2).
#[test]
fn an_upgrade_of_the_basic_attack_is_bought_and_lev_shows_the_class_points() {
    let (mut sim, session) = Hero::at_teacher(1000, 4).enter();
    exchange(&mut sim, session, "shopping 0 0 2 4");
    let lines = exchange(&mut sim, session, "buy 2 4 1804 0");
    assert_eq!(of(&lines, "msg"), ["msg 0 You learned a new skill!"], "{lines:?}");
    assert!(knows(&sim, 1804));
    assert_eq!(of(&lines, "lev"), ["lev 1 0 4 0 100 250 0 6 0 0 10000 0"], "{lines:?}");
    // Sold back: the class points come back.
    let lines = exchange(&mut sim, session, "sell 2 4 1804");
    assert!(!knows(&sim, 1804));
    assert_eq!(of(&lines, "lev"), ["lev 1 0 4 0 100 250 0 8 0 0 10000 0"], "{lines:?}");
}

#[test]
fn selling_a_skill_forgets_it_and_its_upgrades_but_not_a_basic_one() {
    let mut hero = Hero::at_teacher(0, 4);
    hero.skills = vec![200, 1800, 1803];
    let (mut sim, session) = hero.enter();
    exchange(&mut sim, session, "shopping 0 0 2 4");
    assert_eq!(
        exchange(&mut sim, session, "sell 2 4 200"),
        ["say 1 1 10 You can't refund this skill!"]
    );
    let lines = exchange(&mut sim, session, "sell 2 4 1800");
    assert_eq!(of(&lines, "ski").len(), 1);
    assert!(!knows(&sim, 1800) && !knows(&sim, 1803) && knows(&sim, 200));
    assert_eq!(player(&sim).progress().gold(), 0, "no refund");
}

/// The class points are counted after the swap: 6 at job level 3, 1800 (4) and 1802 (2) known, 1803 (2) replaces 1802
/// and fits (PR #18 F2).
#[test]
fn a_replacing_upgrade_counts_the_class_points_of_the_one_it_replaces() {
    let mut hero = Hero::at_teacher(1000, 3);
    hero.skills = vec![1800, 1802];
    let (mut sim, session) = hero.enter();
    exchange(&mut sim, session, "shopping 0 0 2 4");
    let lines = exchange(&mut sim, session, "buy 2 4 1803 0");
    assert_eq!(
        lines,
        ["qna #buy^2^4^1803^1 Do you want to replace the current skill upgrade of that type?"]
    );
    let lines = exchange(&mut sim, session, "buy 2 4 1803 1");
    assert_eq!(of(&lines, "msg"), ["msg 0 You learned a new skill!"], "{lines:?}");
    assert!(knows(&sim, 1803) && !knows(&sim, 1802));
    // Without one to replace, the full cost counts: 1804 (2), an upgrade of 200, on 0 free is refused.
    assert_eq!(exchange(&mut sim, session, "buy 2 4 1804 0"), ["msg 0 Not enough CP."]);
}

/// A cast in progress lands with the skills known when it lands: no skill is bought or sold under it, as under a
/// cooldown (PR #18 F3).
#[test]
fn no_skill_is_bought_or_sold_during_a_cast() {
    let mut hero = Hero::at_teacher(1000, 4);
    hero.skills = vec![203];
    let (mut sim, session) = hero.enter();
    exchange(&mut sim, session, "shopping 0 0 2 4");
    // Skill 203 takes 1 s to cast, aimed at monster 3 (12, 3), 4 cells away.
    let lines = exchange(&mut sim, session, "u_s 3 3 3");
    assert_eq!(of(&lines, "ct").len(), 1, "{lines:?}");
    let wait = ["msg 0 You need to wait for skill cooldowns to finish before learning new ones."];
    assert_eq!(exchange(&mut sim, session, "buy 2 4 1800 0"), wait);
    assert_eq!(exchange(&mut sim, session, "sell 2 4 203"), wait);
    assert!(!knows(&sim, 1800) && knows(&sim, 203));
}
