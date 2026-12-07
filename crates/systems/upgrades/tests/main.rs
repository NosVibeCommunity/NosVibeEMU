//! The tests of `system-upgrades` (`AGENTS.md` §5: one integration-test binary): the simulator running the game's
//! systems on the synthetic content, a client through the real codec. The town's NPC 1 (client ID 1, on (20, 2),
//! dialog 100) opens the partner window from its dialog and the upgrade, jewellery, rarity, sum, specialist and
//! perfection windows as services of its shop's sign 1 (`dialogs.toml`, council P7A N1); the upgrade tables are
//! `synthetic-content/upgrades/equipment.toml` and `cellons.toml`. Every attempt is forced (`upgrade.force`) unless a
//! test says otherwise, and the store's audit is clean after each.

use content::{CellPos, Content};
use game_api::items::{ItemInstance, ItemPlace, ItemsSnapshot, Lines};
use game_api::{OpenWindow, Player, ProgressRecord, Role, WindowKind};
use ids::{AccountId, ChannelId, CharacterId, Class, EquipSlot, Gender, HairColor, HairStyle};
use ids::{ItemInstanceId, ItemVnum, MapId, Pocket, Rarity};
use std::path::Path;
use std::sync::{Arc, OnceLock};
use testkit::sim::{CharacterRecord, CommandCaller, Login, Region, SessionId, SimConfig, Simulator};

mod cards;
mod carving;

const CH1: ChannelId = ChannelId::new(1);
const ME: CharacterId = CharacterId::new(1);

fn content() -> Arc<Content> {
    static CONTENT: OnceLock<Arc<Content>> = OnceLock::new();
    let content = CONTENT.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../synthetic-content");
        Arc::new(content::load(&root).expect("the synthetic content loads"))
    });
    Arc::clone(content)
}

/// The fixtures' item numbers start here, far above the simulator's blocks (which count from 1).
const FIXTURE_IDS: u64 = 100_000;

/// An item numbered `FIXTURE_IDS + id`.
fn item(id: u64, vnum: u32, amount: u16) -> ItemInstance {
    ItemInstance::new(ItemInstanceId::new(FIXTURE_IDS + id), ItemVnum::new(vnum), amount)
}

/// The materials of the synthetic tables, plenty of each, from item number 900 on: upgrade materials 1200–1203 in the
/// etc pocket, the protection scroll 1204, the gold scroll 1205 and perfume 1210 in the main pocket, two level-1
/// cellons 1226 and the cellon eraser 1228.
fn materials() -> Vec<(ItemPlace, ItemInstance)> {
    vec![
        (ItemPlace::Pocket(Pocket::Etc, 0), item(900, 1200, 99)),
        (ItemPlace::Pocket(Pocket::Etc, 1), item(901, 1201, 20)),
        (ItemPlace::Pocket(Pocket::Etc, 2), item(902, 1202, 20)),
        (ItemPlace::Pocket(Pocket::Etc, 3), item(903, 1203, 99)),
        (ItemPlace::Pocket(Pocket::Main, 0), item(904, 1204, 2)),
        (ItemPlace::Pocket(Pocket::Main, 1), item(905, 1205, 2)),
        (ItemPlace::Pocket(Pocket::Main, 2), item(906, 1210, 10)),
        (ItemPlace::Pocket(Pocket::Main, 3), item(907, 1226, 2)),
        (ItemPlace::Pocket(Pocket::Main, 4), item(908, 1228, 1)),
    ]
}

/// A level-1 adventurer with `gold` and `items` (the materials added) on (18, 3) of the town, 2 cells from NPC 1, in
/// the world; what it received on entering is dropped.
fn entered(gold: u64, items: Vec<(ItemPlace, ItemInstance)>) -> (Simulator, SessionId) {
    entered_as((Class::Adventurer, 1, 1), gold, items)
}

/// [`entered`] as a character of `class` at `level` and job level `job`.
fn entered_as(
    (class, level, job_level): (Class, u8, u8),
    gold: u64,
    mut items: Vec<(ItemPlace, ItemInstance)>,
) -> (Simulator, SessionId) {
    let mut sim = Simulator::with_game(content(), SimConfig::default()).expect("the game's registry builds");
    items.extend(materials());
    let progress = ProgressRecord {
        gold,
        ..ProgressRecord::default()
    };
    sim.store_mut().insert(CharacterRecord {
        id: ME,
        name: "Smith".into(),
        class,
        gender: Gender::Male,
        hair_style: HairStyle::new(0),
        hair_color: HairColor::new(0),
        level,
        job_level,
        hero_level: 0,
        hp: 221,
        mp: 60,
        map: MapId::new(1),
        cell: CellPos::new(18, 3),
        items: Box::new(ItemsSnapshot {
            items,
            ..ItemsSnapshot::default()
        }),
        progress: Box::new(progress),
        save_version: 1,
    });
    let session = sim
        .enter(Login {
            account: AccountId::new(1),
            role: Role::GameMaster,
            character: ME,
            channel: CH1,
            region: Region::English,
        })
        .expect("the character enters");
    sim.received(session).expect("the session is open");
    (sim, session)
}

fn exchange(sim: &mut Simulator, session: SessionId, line: &str) -> Vec<String> {
    sim.send(session, &[line]).expect("the session is open");
    sim.received(session).expect("the session is open")
}

fn command(sim: &mut Simulator, name: &str, args: &str) -> String {
    sim.command(CH1, name, args, CommandCaller::Operator)
        .expect("the shard answers")
        .unwrap_or_else(|e| panic!("{name} {args}: {e}"))
}

/// Forces the next attempt's outcomes (and draws) in order.
fn force(sim: &mut Simulator, outcomes: &[&str]) {
    for outcome in outcomes {
        command(sim, "upgrade.force", &format!("outcome={outcome} count=1 player=Smith"));
    }
}

fn me(sim: &Simulator) -> &Player {
    let world = sim.shard(0).expect("one shard").world();
    world
        .player(world.player_by_character(ME).expect("in the world"))
        .expect("its row")
}

fn at(sim: &Simulator, place: ItemPlace) -> Option<&ItemInstance> {
    me(sim).items().get(place)
}

fn has(lines: &[String], prefix: &str) -> bool {
    lines.iter().any(|line| line.starts_with(prefix))
}

/// The store's audit of the character is clean: the gold log chains to the stored gold, every stored item was created
/// and none destroyed (D142).
fn audit_clean(sim: &Simulator) {
    let report = sim.store().audit("Smith").expect("the character is stored");
    assert!(report.is_clean(), "the audit is clean: {report:?}");
}

const WEAPON: ItemPlace = ItemPlace::Pocket(Pocket::Equipment, 0);
const SECOND: ItemPlace = ItemPlace::Pocket(Pocket::Equipment, 1);

fn open(sim: &mut Simulator, session: SessionId, run: &str) {
    let lines = exchange(sim, session, run);
    assert!(has(&lines, "wopen"), "{run} opens its window: {lines:?}");
}

#[test]
fn a_forced_success_raises_the_upgrade_spends_gold_and_materials_and_holds_the_answer_until_stored() {
    let (mut sim, session) = entered(10_000, vec![(WEAPON, item(1, 1, 1))]);
    open(&mut sim, session, "n_run 2 0 2 1");
    force(&mut sim, &["success"]);
    let lines = exchange(&mut sim, session, "up_gr 1 0 0");
    assert!(has(&lines, "gold 9500 0"), "{lines:?}");
    assert!(has(&lines, "ivn 0 0.1.0.1.0.0"), "the weapon at +1: {lines:?}");
    assert!(has(&lines, "eff 1 1 3005"), "{lines:?}");
    assert!(has(&lines, "msg 0 Upgrade successful!"), "{lines:?}");
    assert!(has(&lines, "shop_end 1"), "{lines:?}");
    assert_eq!(at(&sim, WEAPON).map(|item| item.upgrade), Some(1));
    // The row of +0: 500 gold, two of 1200 and one of 1201.
    assert_eq!(
        at(&sim, ItemPlace::Pocket(Pocket::Etc, 0)).map(|item| item.amount),
        Some(97)
    );
    assert_eq!(
        at(&sim, ItemPlace::Pocket(Pocket::Etc, 1)).map(|item| item.amount),
        Some(19)
    );
    assert!(!me(&sim).is_holding(), "released: the save is stored");
    audit_clean(&sim);
}

#[test]
fn a_failure_destroys_the_item_unless_a_scroll_protects_it() {
    let (mut sim, session) = entered(10_000, vec![(WEAPON, item(1, 1, 1)), (SECOND, item(2, 1, 1))]);
    open(&mut sim, session, "n_run 2 0 2 1");
    force(&mut sim, &["fail"]);
    let lines = exchange(&mut sim, session, "up_gr 1 0 0");
    assert!(has(&lines, "msg 0 Upgrade failed!"), "{lines:?}");
    assert!(at(&sim, WEAPON).is_none(), "destroyed");

    force(&mut sim, &["fail"]);
    let lines = exchange(&mut sim, session, "up_gr 20 0 1");
    assert!(has(&lines, "msg 0 Upgrade failed but the item was saved."), "{lines:?}");
    assert!(at(&sim, SECOND).is_some(), "kept");
    assert_eq!(
        at(&sim, ItemPlace::Pocket(Pocket::Main, 0)).map(|item| item.amount),
        Some(1),
        "one scroll spent"
    );
    audit_clean(&sim);
}

#[test]
fn the_gold_scroll_halves_the_gold_and_its_materials() {
    let mut weapon = item(1, 1, 1);
    weapon.upgrade = 2;
    let (mut sim, session) = entered(10_000, vec![(WEAPON, weapon)]);
    open(&mut sim, session, "n_run 2 0 2 1");
    force(&mut sim, &["success"]);
    let lines = exchange(&mut sim, session, "up_gr 43 0 0");
    // The row of +2: 2000 gold and six of 1200 (both halved), one of 1202 (not listed: whole), the gold scroll.
    assert!(has(&lines, "gold 9000 0"), "{lines:?}");
    assert_eq!(
        at(&sim, ItemPlace::Pocket(Pocket::Etc, 0)).map(|item| item.amount),
        Some(96)
    );
    assert_eq!(
        at(&sim, ItemPlace::Pocket(Pocket::Etc, 2)).map(|item| item.amount),
        Some(19)
    );
    assert_eq!(
        at(&sim, ItemPlace::Pocket(Pocket::Main, 1)).map(|item| item.amount),
        Some(1)
    );
    assert_eq!(at(&sim, WEAPON).map(|item| item.upgrade), Some(3));
    audit_clean(&sim);
}

#[test]
fn a_fixed_item_needs_the_reinforcement_amulet_and_spends_a_charge() {
    let fixed = |id| {
        let mut weapon = item(id, 1, 1);
        weapon.upgrade = 2;
        weapon.lines = Some(Box::new(Lines {
            fixed: true,
            ..Lines::default()
        }));
        weapon
    };
    // Refused without the amulet, before anything is spent.
    let (mut sim, session) = entered(10_000, vec![(WEAPON, fixed(1))]);
    open(&mut sim, session, "n_run 2 0 2 1");
    let lines = exchange(&mut sim, session, "up_gr 1 0 0");
    assert!(
        has(&lines, "say 1 1 10 You can't gamble with fixed level items."),
        "{lines:?}"
    );
    assert_eq!(me(&sim).progress().gold(), 10_000);

    // With the reinforcement amulet worn: a charge of its five spent; a forced "fixed" fails on a fixed item (its
    // share goes to fail), the scroll keeps it.
    let amulet = (ItemPlace::Worn(EquipSlot::Amulet), item(50, 1209, 1));
    let (mut sim, session) = entered(10_000, vec![(WEAPON, fixed(1)), amulet]);
    open(&mut sim, session, "n_run 2 0 2 1");
    force(&mut sim, &["fixed"]);
    let lines = exchange(&mut sim, session, "up_gr 20 0 0");
    assert!(has(&lines, "bf 1 1 4.62.5"), "the amulet's charges: {lines:?}");
    assert!(has(&lines, "msg 0 Upgrade failed but the item was saved."), "{lines:?}");
    let charges = at(&sim, ItemPlace::Worn(EquipSlot::Amulet))
        .and_then(|item| item.lines.as_deref())
        .and_then(|lines| lines.charges);
    assert_eq!(charges, Some(4));
    audit_clean(&sim);
}

#[test]
fn a_heroic_item_reads_the_heroic_table() {
    let (mut sim, session) = entered(10_000, vec![(WEAPON, item(1, 65, 1))]);
    open(&mut sim, session, "n_run 2 0 2 1");
    force(&mut sim, &["success"]);
    let lines = exchange(&mut sim, session, "up_gr 1 0 0");
    assert!(has(&lines, "gold 5000 0"), "the heroic row's 5000 gold: {lines:?}");
}

#[test]
fn no_window_no_reach_and_no_row_are_refused_before_anything_is_spent() {
    let (mut sim, session) = entered(10_000, vec![(WEAPON, item(1, 1, 1))]);
    // No window open.
    assert_eq!(exchange(&mut sim, session, "up_gr 1 0 0"), ["guri 6 1 1 0 0"]);
    // The jewellery window does not allow the upgrade; an unknown type does nothing either.
    open(&mut sim, session, "n_run 10 0 2 1");
    assert_eq!(exchange(&mut sim, session, "up_gr 1 0 0"), ["guri 6 1 1 0 0"]);
    assert_eq!(exchange(&mut sim, session, "up_gr 50 0 0"), ["guri 6 1 1 0 0"]);
    assert_eq!(me(&sim).progress().gold(), 10_000);
}

#[test]
fn a_busy_player_is_refused_until_its_answer_is_stored() {
    let (mut sim, session) = entered(10_000, vec![(WEAPON, item(1, 1, 1))]);
    open(&mut sim, session, "n_run 2 0 2 1");
    sim.store_mut().fail_next(8);
    force(&mut sim, &["success", "success"]);
    let lines = exchange(&mut sim, session, "up_gr 1 0 0");
    assert!(
        !has(&lines, "msg 0 Upgrade successful!"),
        "held while the save fails: {lines:?}"
    );
    let lines = exchange(&mut sim, session, "up_gr 1 0 0");
    assert!(
        has(&lines, "say 1 1 10 Your last action is still being saved."),
        "{lines:?}"
    );
    assert_eq!(at(&sim, WEAPON).map(|item| item.upgrade), Some(1), "one attempt only");
}

/// Council P7B U3: while the answer waits for its save, the upgraded item cannot be moved, worn or destroyed (the held
/// `ivn` of its slot, released later, would overwrite where it went); once stored it can.
#[test]
fn items_stay_in_place_while_an_answer_is_held() {
    let (mut sim, session) = entered(10_000, vec![(WEAPON, item(1, 1, 1))]);
    open(&mut sim, session, "n_run 2 0 2 1");
    sim.store_mut().fail_next(1);
    force(&mut sim, &["success"]);
    exchange(&mut sim, session, "up_gr 1 0 0");
    assert!(me(&sim).is_holding());
    for line in ["mvi 0 0 1 5", "wear 0 0", "b_i 0 0 2"] {
        let lines = exchange(&mut sim, session, line);
        assert!(
            has(&lines, "say 1 1 10 Your last action is still being saved."),
            "{line}: {lines:?}"
        );
    }
    assert_eq!(at(&sim, WEAPON).map(|item| item.upgrade), Some(1), "in place");
    sim.advance(10_000).expect("the shard runs");
    assert!(!me(&sim).is_holding());
    let lines = exchange(&mut sim, session, "mvi 0 0 1 5");
    assert!(!has(&lines, "say 1 1 10 Your last action"), "{lines:?}");
    assert!(at(&sim, WEAPON).is_none(), "moved once stored");
    audit_clean(&sim);
}

/// Council P7B U4: each protection scroll used from the inventory opens its own window (`guri 12 1 <character> <window>
/// 0`, the reference's codes), and its `up_gr` needs no NPC window, only the scroll.
#[test]
fn a_protection_scroll_opens_its_window_and_its_attempt_needs_no_npc() {
    let scrolls = vec![
        (WEAPON, item(1, 1, 1)),
        (ItemPlace::Pocket(Pocket::Main, 5), item(60, 1236, 1)),
        (ItemPlace::Pocket(Pocket::Main, 6), item(61, 1248, 1)),
        (ItemPlace::Pocket(Pocket::Main, 7), item(62, 1229, 1)),
    ];
    let (mut sim, session) = entered(10_000, scrolls);
    for (slot, window) in [(0, 26), (1, 61), (5, 27), (6, 28), (7, 90)] {
        assert_eq!(
            exchange(&mut sim, session, &format!("u_i 1 1 1 {slot}")),
            [format!("guri 12 1 1 {window} 0")],
            "the scroll of main slot {slot}"
        );
    }
    // No NPC window open: the protection scroll's attempt goes ahead (the scroll is carried) and spends it.
    force(&mut sim, &["success"]);
    let lines = exchange(&mut sim, session, "up_gr 20 0 0");
    assert!(has(&lines, "msg 0 Upgrade successful!"), "{lines:?}");
    assert_eq!(
        at(&sim, ItemPlace::Pocket(Pocket::Main, 0)).map(|item| item.amount),
        Some(1)
    );
    audit_clean(&sim);
}

#[test]
fn a_scroll_attempt_without_the_scroll_is_refused_before_anything_is_spent() {
    let (mut sim, session) = entered(10_000, vec![(WEAPON, item(1, 1, 1))]);
    // The two protection scrolls spent by two attempts; the third has none.
    force(&mut sim, &["success", "success"]);
    exchange(&mut sim, session, "up_gr 20 0 0");
    exchange(&mut sim, session, "up_gr 20 0 0");
    let gold = me(&sim).progress().gold();
    let lines = exchange(&mut sim, session, "up_gr 20 0 0");
    assert!(has(&lines, "say 1 1 10 Not enough items"), "{lines:?}");
    assert_eq!(me(&sim).progress().gold(), gold, "nothing spent");
    assert_eq!(at(&sim, WEAPON).map(|item| item.upgrade), Some(2));
}

#[test]
fn the_sum_fuses_two_gloves_and_a_failure_destroys_both() {
    let gloves = |id| item(id, 62, 1);
    let (mut sim, session) = entered(
        20_000,
        vec![
            (WEAPON, gloves(1)),
            (SECOND, gloves(2)),
            (ItemPlace::Pocket(Pocket::Equipment, 2), gloves(3)),
        ],
    );
    open(&mut sim, session, "n_run 12 8 2 1");
    force(&mut sim, &["success"]);
    let lines = exchange(&mut sim, session, "up_gr 8 0 0 0 1");
    assert!(has(&lines, "pdti 10 62 1 0 1 0"), "the left one's slot: {lines:?}");
    assert!(has(&lines, "msg 0 Combination successful!"), "{lines:?}");
    let left = at(&sim, WEAPON).expect("the left one stays");
    assert_eq!(left.upgrade, 1);
    assert_eq!(left.lines.as_deref().map(|lines| lines.resistances), Some([5, 0, 0, 2]));
    assert!(at(&sim, SECOND).is_none(), "the right one is gone");

    // A different kind (gloves and the weapon slot's item) is refused and answered.
    force(&mut sim, &["fail"]);
    let lines = exchange(&mut sim, session, "up_gr 8 0 0 0 2");
    assert!(has(&lines, "msg 0 Combination failed."), "{lines:?}");
    assert!(at(&sim, WEAPON).is_none() && at(&sim, ItemPlace::Pocket(Pocket::Equipment, 2)).is_none());
    audit_clean(&sim);
}

#[test]
fn a_cellon_adds_a_drawn_line_and_is_spent_either_way() {
    let ring = ItemPlace::Pocket(Pocket::Equipment, 0);
    let (mut sim, session) = entered(10_000, vec![(ring, item(1, 30, 1))]);
    open(&mut sim, session, "n_run 10 0 2 1");
    // Success, the first option of level 1, the lowest value.
    force(&mut sim, &["success", "0", "0"]);
    let lines = exchange(&mut sim, session, "up_gr 3 0 0 0 0 1 3");
    assert!(has(&lines, "msg 0 Option added."), "{lines:?}");
    assert!(has(&lines, "gold 9300 0"), "{lines:?}");
    let cellons = at(&sim, ring)
        .and_then(|item| item.lines.as_deref())
        .map(|lines| lines.cellons.len());
    assert_eq!(cellons, Some(1));
    // A failure spends the second cellon.
    force(&mut sim, &["fail"]);
    let lines = exchange(&mut sim, session, "up_gr 3 0 0 0 0 1 3");
    assert!(has(&lines, "msg 0 The Cellon has disappeared"), "{lines:?}");
    assert!(
        at(&sim, ItemPlace::Pocket(Pocket::Main, 3)).is_none(),
        "both cellons spent"
    );
    // The eraser clears the lines.
    let lines = exchange(&mut sim, session, "u_i 1 1 1 4 0 0 0 0");
    assert!(has(&lines, "msg 0 The cellon option has been erased."), "{lines:?}");
    let left = at(&sim, ring)
        .and_then(|item| item.lines.as_deref())
        .map_or(0, |lines| lines.cellons.len());
    assert_eq!(left, 0);
    audit_clean(&sim);
}

/// PR #19 B1: the cellon is spent from the slot the request names, not from the first stack of its number, and the
/// slot answered is that one.
#[test]
fn a_cellon_is_spent_from_the_chosen_slot() {
    let ring = ItemPlace::Pocket(Pocket::Equipment, 0);
    let chosen = ItemPlace::Pocket(Pocket::Main, 5);
    let (mut sim, session) = entered(10_000, vec![(ring, item(1, 30, 1)), (chosen, item(2, 1226, 1))]);
    open(&mut sim, session, "n_run 10 0 2 1");
    force(&mut sim, &["fail"]);
    let lines = exchange(&mut sim, session, "up_gr 3 0 0 0 0 1 5");
    assert!(has(&lines, "msg 0 The Cellon has disappeared"), "{lines:?}");
    assert!(at(&sim, chosen).is_none(), "the chosen cellon is spent");
    assert_eq!(
        at(&sim, ItemPlace::Pocket(Pocket::Main, 3)).map(|stack| stack.amount),
        Some(2),
        "the first stack is untouched"
    );
    assert!(has(&lines, "ivn 1 5."), "the chosen slot is answered: {lines:?}");
    assert!(!has(&lines, "ivn 1 3."), "the first stack's slot is not: {lines:?}");
    audit_clean(&sim);
}

#[test]
fn partner_conversion_replaces_the_item_with_its_partner_version() {
    let mut bow = item(1, 67, 1);
    bow.upgrade = 3;
    bow.rarity = Rarity::new(2).unwrap();
    let (mut sim, session) = entered(10_000, vec![(WEAPON, bow)]);
    open(&mut sim, session, "n_run 12 0 2 1");
    let lines = exchange(&mut sim, session, "up_gr 0 0 0");
    assert!(
        has(&lines, "msg 0 The item has been changed into partner equipment."),
        "{lines:?}"
    );
    let partner = at(&sim, WEAPON).expect("the partner version");
    assert_eq!(
        (partner.vnum, partner.upgrade, partner.rarity.get()),
        (ItemVnum::new(1080), 3, 2)
    );
    assert_ne!(partner.id, ItemInstanceId::new(FIXTURE_IDS + 1), "a new item");
    // 2000 + 300 × level 1.
    assert!(has(&lines, "gold 7700 0"), "{lines:?}");
    audit_clean(&sim);

    // Council P7B U10: the source item stays its numbers and tooltip: the sheet and `e_info` read the bow's (18–24,
    // hit 30, price 90; the template 1080's are 8–12, hit 10), `e_info` names the template and the bow as its original.
    let partner = at(&sim, WEAPON).expect("the partner version");
    assert_eq!(partner.stats_vnum(), ItemVnum::new(67));
    let info = exchange(&mut sim, session, "eqinfo 1 0");
    let fields: Vec<&str> = info.first().map(|line| line.split(' ').collect()).unwrap_or_default();
    assert_eq!(
        (
            fields.get(2),
            fields.get(7),
            fields.get(8),
            fields.get(9),
            fields.get(14),
            fields.get(15)
        ),
        (
            Some(&"1080"),
            Some(&"18"),
            Some(&"24"),
            Some(&"30"),
            Some(&"90"),
            Some(&"67")
        ),
        "{info:?}"
    );
}

#[test]
fn perfume_binds_an_item_of_another_to_the_user() {
    let mut armour = item(1, 1, 1);
    armour.rarity = Rarity::new(1).unwrap();
    armour.bound = Some(CharacterId::new(99));
    let (mut sim, session) = entered(10_000, vec![(WEAPON, armour)]);
    let lines = exchange(&mut sim, session, "u_i 1 1 1 2");
    assert_eq!(lines, ["guri 18 1 0 1"]);
    let lines = exchange(&mut sim, session, "guri 205 0 0 0");
    assert!(
        has(&lines, "info You have removed the previous owner's smell"),
        "{lines:?}"
    );
    assert_eq!(at(&sim, WEAPON).and_then(|item| item.bound), Some(ME));
    assert_eq!(
        at(&sim, ItemPlace::Pocket(Pocket::Main, 2)).map(|item| item.amount),
        Some(9)
    );
    audit_clean(&sim);
}

fn rarity_of(sim: &Simulator, place: ItemPlace) -> Option<i8> {
    at(sim, place).map(|item| item.rarity.get())
}

#[test]
fn an_unprotected_gamble_asks_first_then_draws_the_new_rarity_and_rolls_its_bonus() {
    let (mut sim, session) = entered(10_000, vec![(WEAPON, item(1, 1, 1))]);
    open(&mut sim, session, "n_run 12 7 2 1");
    let lines = exchange(&mut sim, session, "up_gr 7 0 0");
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(
        lines[0].starts_with("qna #up_gr^7^0^0^1 You have no protection amulet."),
        "{lines:?}"
    );
    assert_eq!(me(&sim).progress().gold(), 10_000, "nothing spent before the answer");

    // Success, then the draw's last number: a normal item never draws 8 (D146), its highest is 7.
    force(&mut sim, &["success", "999999"]);
    let lines = exchange(&mut sim, session, "up_gr 7 0 0 1");
    assert!(
        has(&lines, "msg 0 Gambling succeeded! New rarity level: 7"),
        "{lines:?}"
    );
    assert!(has(&lines, "gold 9500 0"), "{lines:?}");
    assert_eq!(rarity_of(&sim, WEAPON), Some(7));
    assert!(
        !at(&sim, WEAPON).expect("kept").bonus.is_none(),
        "the bonus rolled for rarity 7"
    );

    // A failure without protection destroys it.
    force(&mut sim, &["fail"]);
    let lines = exchange(&mut sim, session, "up_gr 7 0 0 1");
    assert!(
        has(&lines, "msg 0 Gambling failed! The item was destroyed."),
        "{lines:?}"
    );
    assert!(at(&sim, WEAPON).is_none());
    audit_clean(&sim);
}

#[test]
fn the_scroll_keeps_the_item_and_a_lower_rarity_does_not_apply() {
    let mut sword = item(1, 1, 1);
    sword.rarity = Rarity::new(5).unwrap();
    let (mut sim, session) = entered(10_000, vec![(WEAPON, sword)]);
    open(&mut sim, session, "n_run 12 7 2 1");
    // Success, but the draw's first number is rarity 1: lower, so the item keeps 5.
    force(&mut sim, &["success", "0"]);
    let lines = exchange(&mut sim, session, "up_gr 21 0 0");
    assert!(
        has(
            &lines,
            "msg 0 Gambling failed, but the item was saved from destruction."
        ),
        "{lines:?}"
    );
    assert_eq!(rarity_of(&sim, WEAPON), Some(5));
    force(&mut sim, &["fail"]);
    exchange(&mut sim, session, "up_gr 21 0 0");
    assert_eq!(rarity_of(&sim, WEAPON), Some(5), "kept on a failure");
    assert!(
        at(&sim, ItemPlace::Pocket(Pocket::Main, 0)).is_none(),
        "both scrolls spent"
    );
    audit_clean(&sim);
}

/// Council P7B U7: `up_gr 21` is the scroll's gamble whatever amulet is worn: the increase amulet does not raise the
/// item for free, a heroic amulet does not refuse it, and no charge is spent.
#[test]
fn the_scroll_gamble_ignores_the_worn_amulet() {
    let increase = (ItemPlace::Worn(EquipSlot::Amulet), item(50, 1207, 1));
    let (mut sim, session) = entered(10_000, vec![(WEAPON, item(1, 1, 1)), increase]);
    force(&mut sim, &["fail"]);
    let lines = exchange(&mut sim, session, "up_gr 21 0 0");
    assert!(
        has(
            &lines,
            "msg 0 Gambling failed, but the item was saved from destruction."
        ),
        "a gamble, not the amulet's increase: {lines:?}"
    );
    assert!(me(&sim).progress().gold() < 10_000, "the gamble's gold spent");
    assert!(
        at(&sim, ItemPlace::Worn(EquipSlot::Amulet)).is_some(),
        "the amulet kept"
    );

    let heroic = (ItemPlace::Worn(EquipSlot::Amulet), item(50, 1208, 1));
    let (mut sim, session) = entered(10_000, vec![(WEAPON, item(1, 1, 1)), heroic]);
    force(&mut sim, &["fail"]);
    let lines = exchange(&mut sim, session, "up_gr 21 0 0");
    assert!(
        !has(&lines, "msg 0 You can't gamble non-heroic items with that."),
        "{lines:?}"
    );
    let charges = at(&sim, ItemPlace::Worn(EquipSlot::Amulet))
        .and_then(|item| item.lines.as_deref())
        .and_then(|lines| lines.charges);
    assert_eq!(charges, None, "no charge spent");
    audit_clean(&sim);
}

#[test]
fn amulets_protect_raise_and_refuse_the_other_kind() {
    let protection = (ItemPlace::Worn(EquipSlot::Amulet), item(50, 1206, 1));
    let (mut sim, session) = entered(10_000, vec![(WEAPON, item(1, 1, 1)), protection]);
    open(&mut sim, session, "n_run 12 7 2 1");
    force(&mut sim, &["fail"]);
    let lines = exchange(&mut sim, session, "up_gr 7 0 0");
    assert!(
        has(&lines, "msg 0 The item was not destroyed, thanks to the amulet!"),
        "{lines:?}"
    );
    let charges = at(&sim, ItemPlace::Worn(EquipSlot::Amulet))
        .and_then(|item| item.lines.as_deref())
        .and_then(|lines| lines.charges);
    assert_eq!(charges, Some(2), "one of three spent");

    // The increase amulet: +1 without a cost or a roll, then it is gone.
    let increase = (ItemPlace::Worn(EquipSlot::Amulet), item(50, 1207, 1));
    let (mut sim, session) = entered(10_000, vec![(WEAPON, item(1, 1, 1)), increase]);
    open(&mut sim, session, "n_run 12 7 2 1");
    let lines = exchange(&mut sim, session, "up_gr 7 0 0");
    assert!(
        has(&lines, "msg 0 Gambling succeeded! New rarity level: 1"),
        "{lines:?}"
    );
    assert_eq!(me(&sim).progress().gold(), 10_000);
    assert!(at(&sim, ItemPlace::Worn(EquipSlot::Amulet)).is_none(), "spent");
    audit_clean(&sim);

    // A heroic amulet on a normal item: refused, nothing spent.
    let heroic = (ItemPlace::Worn(EquipSlot::Amulet), item(50, 1208, 1));
    let (mut sim, session) = entered(10_000, vec![(WEAPON, item(1, 1, 1)), heroic]);
    open(&mut sim, session, "n_run 12 7 2 1");
    let lines = exchange(&mut sim, session, "up_gr 7 0 0");
    assert!(
        has(&lines, "msg 0 You can't gamble non-heroic items with that."),
        "{lines:?}"
    );
    assert_eq!(me(&sim).progress().gold(), 10_000);
}

#[test]
fn a_shell_amulets_success_gives_the_item_a_drawn_shell() {
    // The heroic shell amulet on a heroic sword with an old shell: success, the new rarity 1 (the draw's first
    // number), then the shell kind among those the content can draw for rarity 1 (perfect alone: no PvP table).
    let mut sword = item(1, 65, 1);
    sword.lines = Some(Box::new(Lines {
        shell: Some(game_api::items::ShellLines::new(
            10,
            vec![game_api::items::ShellLine {
                grade: content::ShellGrade::C,
                option: ids::ShellOptionId::new(51),
                value: 1,
                weight: 0,
            }]
            .into_boxed_slice(),
        )),
        ..Lines::default()
    }));
    let amulet = (ItemPlace::Worn(EquipSlot::Amulet), item(50, 1208, 1));
    let (mut sim, session) = entered(10_000, vec![(WEAPON, sword), amulet]);
    open(&mut sim, session, "n_run 12 7 2 1");
    force(&mut sim, &["success", "0"]);
    let lines = exchange(&mut sim, session, "up_gr 7 0 0");
    assert!(
        has(&lines, "msg 0 Gambling succeeded! New rarity level: 1"),
        "{lines:?}"
    );
    let shell = at(&sim, WEAPON)
        .and_then(|item| item.lines.as_deref())
        .and_then(|lines| lines.shell.clone())
        .expect("a shell drawn");
    assert_eq!(shell.level, rarity_shell_level());
    assert!(
        shell.lines.iter().all(|line| [1, 9].contains(&line.option.get())),
        "the old line replaced by the weapon table's: {shell:?}"
    );
    assert!(!shell.lines.is_empty());
    let event = sim
        .store()
        .item_events(ME)
        .map(|(_, event)| event)
        .filter(|event| &*event.source == "upgrade rarity")
        .filter_map(|event| event.detail.clone())
        .find(|detail| detail.contains("\"rarity\""))
        .expect("the attempt's event");
    assert!(event.contains("\"shell\":{\"kind\":\"perfect\""), "{event}");
    audit_clean(&sim);
}

fn rarity_shell_level() -> u16 {
    system_upgrades::rarity::AMULET_SHELL_LEVEL
}

/// The eraser in the client's real layout, `u_i 1 <character> <pocket> <slot> 1 1 <jewel pocket> <jewel slot>`: the
/// jewel's place is the seventh and eighth fields after the header (`cellons::target`, task 7.6).
#[test]
fn the_eraser_reads_the_jewel_from_the_clients_u_i_layout() {
    let ring = ItemPlace::Pocket(Pocket::Equipment, 3);
    let (mut sim, session) = entered(10_000, vec![(ring, item(1, 30, 1))]);
    open(&mut sim, session, "n_run 10 0 2 1");
    force(&mut sim, &["success", "0", "0"]);
    let lines = exchange(&mut sim, session, "up_gr 3 0 0 3 0 1 3");
    assert!(has(&lines, "msg 0 Option added."), "{lines:?}");
    let lines = exchange(&mut sim, session, "u_i 1 1 1 4 1 1 0 3");
    assert!(has(&lines, "msg 0 The cellon option has been erased."), "{lines:?}");
    assert!(
        at(&sim, ring).and_then(|item| item.lines.as_deref()).is_none(),
        "no line left"
    );
    assert!(
        at(&sim, ItemPlace::Pocket(Pocket::Main, 4)).is_none(),
        "the eraser spent"
    );
    audit_clean(&sim);
}

/// The upgrade windows are services of NPC 1's shop sign, not buttons of its dialog (council P7A N1): each `n_run`
/// opens its window and records it on the player, which the type's gate reads (the attempts of every type run through
/// these windows in the tests above, `cards` and `scenarios/upgrades`).
#[test]
fn the_shop_signs_services_open_the_upgrade_windows() {
    let content = content();
    let dialog = content.dialogs().get(100).unwrap();
    for (kind, arg, code) in [(2, 0, 1), (10, 0, 3), (12, 7, 7), (12, 8, 8), (12, 9, 9), (12, 41, 41)] {
        assert!(
            !dialog.offers_run(kind, arg),
            "n_run {kind} {arg} is the sign's, not the dialog's"
        );
        let (mut sim, session) = entered(10_000, Vec::new());
        let lines = exchange(&mut sim, session, &format!("n_run {kind} {arg} 2 1"));
        assert!(has(&lines, &format!("wopen {code} 0")), "n_run {kind} {arg}: {lines:?}");
        assert!(
            matches!(me(&sim).window(), Some(&OpenWindow { window: WindowKind::Npc { code: open }, .. }) if open == code),
            "n_run {kind} {arg} records window {code}"
        );
    }
}

/// A reload that takes the sign's service away closes the way in: the window open is refused at use (as the shop
/// windows, council P7A N9); the NPC is still there.
#[test]
fn a_reload_that_takes_the_service_away_refuses_the_open_window() {
    let (mut sim, session) = entered(10_000, vec![(WEAPON, item(1, 1, 1))]);
    open(&mut sim, session, "n_run 2 0 2 1");
    let base = content();
    let text = String::from_utf8(base.source().file("dialogs.toml").unwrap().to_vec()).unwrap();
    let from = "services = [1, 2, 4, 6, 10, 12, 20, 45]";
    assert!(text.contains(from));
    let mut changes = content::ChangeSet::new();
    changes.write(
        "dialogs.toml",
        text.replacen(from, "services = [1, 2, 6, 10, 12, 20, 45]", 1)
            .into_bytes(),
    );
    let (next, diff, _) = content::prepare(&base, changes)
        .expect("the change set is valid")
        .into_parts();
    sim.commit_content(Arc::new(next), Arc::new(diff)).unwrap();
    sim.received(session).unwrap();
    assert_eq!(exchange(&mut sim, session, "up_gr 1 0 0"), ["guri 6 1 1 0 0"]);
    assert_eq!(me(&sim).progress().gold(), 10_000);
    // The jewellery service is still offered: its window opens.
    open(&mut sim, session, "n_run 10 0 2 1");
}

/// Council P7B U11: the release scroll unfixes a fixed item (its `ivn`, `eff 3003`, `guri 17 1 <slot>`, the green
/// line), spent; on an item that is not fixed it is refused and kept.
///
/// Source: reference server, the upgrade item handler (release scroll).
#[test]
fn the_release_scroll_unfixes_a_fixed_item() {
    let mut fixed = item(1, 1, 1);
    fixed.lines = Some(Box::new(Lines {
        fixed: true,
        ..Lines::default()
    }));
    let scroll = (ItemPlace::Pocket(Pocket::Main, 5), item(70, 1260, 2));
    let (mut sim, session) = entered(0, vec![(WEAPON, fixed), (SECOND, item(2, 1, 1)), scroll]);
    let lines = exchange(&mut sim, session, "u_i 1 1 1 5 0 0 0 1");
    assert!(has(&lines, "say 1 1 11 This item's level is not fixed."), "{lines:?}");
    let lines = exchange(&mut sim, session, "u_i 1 1 1 5 0 0 0 0");
    assert!(has(&lines, "eff 1 1 3003"), "{lines:?}");
    assert!(has(&lines, "guri 17 1 0 1"), "{lines:?}");
    assert!(
        has(&lines, "say 1 1 12 Your item is no longer level fixed!"),
        "{lines:?}"
    );
    assert!(
        at(&sim, WEAPON).is_some_and(|item| item.lines.is_none()),
        "no longer fixed"
    );
    assert_eq!(
        at(&sim, ItemPlace::Pocket(Pocket::Main, 5)).map(|item| item.amount),
        Some(1)
    );
    audit_clean(&sim);
}
