//! Transforming, the refusals, turning back and its cooldown, the drain and the refill, in the simulator with the
//! game's systems (`docs/spec/specialists/transformation.md`, `points.md`).

use crate::support::{
    CARD, FIELD, FIRE_CARD, FIRE_FAIRY, LONG_COOLDOWN, MAX_NORMAL, TOWN, WATER_FAIRY, command, enter, game, hero,
    player, send, transform, with,
};

#[test]
fn the_bar_then_sl_1_transforms_and_the_map_sees_the_look() {
    let mut sim = game();
    let (one, _) = enter(&mut sim, hero(1, Some(CARD), None, TOWN, (5, 5)));
    let (two, _) = enter(&mut sim, hero(2, None, None, TOWN, (6, 5)));
    sim.received(one).unwrap();

    let lines = send(&mut sim, one, &["sl 0"]);
    assert_eq!(with(&lines, "delay"), ["delay 2000 3 #sl^1"]);
    assert_eq!(with(&lines, "guri"), ["guri 2 1 1 0"]);
    assert_eq!(with(&sim.received(two).unwrap(), "guri"), ["guri 2 1 1 0"]);

    // Before the bar is over, `sl 1` does nothing.
    sim.advance(1_900).unwrap();
    sim.received(one).unwrap();
    assert!(send(&mut sim, one, &["sl 1"]).is_empty());
    assert!(player(&sim, 1).specialist.is_none());

    sim.advance(100).unwrap();
    sim.received(one).unwrap();
    let lines = send(&mut sim, one, &["sl 1"]);
    let at = |prefix: &str| lines.iter().position(|line| line.starts_with(prefix)).unwrap();
    assert_eq!(with(&lines, "sp "), ["sp 0 5000 1000 1000"]);
    assert_eq!(with(&lines, "c_mode"), ["c_mode 1 1 2 0 0 0 100 0"]);
    assert_eq!(with(&lines, "guri"), ["guri 6 1 1 0 0"]);
    assert_eq!(with(&lines, "eff"), ["eff 1 1 196"]);
    assert!(at("sp ") < at("c_mode") && at("c_mode") < at("guri") && at("guri") < at("eff"));
    let t = player(&sim, 1).specialist.as_deref().expect("transformed");
    assert_eq!((t.vnum, t.morph), (CARD, 2));

    let seen = sim.received(two).unwrap();
    assert_eq!(with(&seen, "c_mode"), ["c_mode 1 1 2 0 0 0 100 0"]);

    // A player joining later sees the form in `in`.
    let (_, joined) = enter(&mut sim, hero(3, None, None, TOWN, (7, 5)));
    let in_one = with(&joined, "in 1 Hero1").pop().expect("Hero1's in");
    let fields: Vec<&str> = in_one.split(' ').collect();
    // `morph` follows `no_entry_effect`, after the fairy fields: the 24th word (`in` first).
    assert_eq!(fields.get(23), Some(&"2"), "{in_one}");
}

#[test]
fn without_a_card_sl_is_refused_with_its_message() {
    let mut sim = game();
    let (one, _) = enter(&mut sim, hero(1, None, None, TOWN, (5, 5)));
    let lines = send(&mut sim, one, &["sl 0"]);
    assert_eq!(lines, ["msg 0 You are not wearing a Specialist Card!"]);
}

#[test]
fn a_debuff_refuses_and_ends_the_dancing() {
    let mut sim = game();
    let (one, _) = enter(&mut sim, hero(1, Some(CARD), None, TOWN, (5, 5)));
    command(&mut sim, "buff.apply", "card=1 player=Hero1");
    sim.received(one).unwrap();
    let lines = send(&mut sim, one, &["sl 0"]);
    assert_eq!(
        lines,
        [
            "msg 0 You can't remove the Specialist Card because of a negative effect.",
            "guri 6 1 1 0 0"
        ]
    );
}

#[test]
fn a_fairy_of_another_element_refuses_at_the_end_of_the_bar() {
    let mut sim = game();
    let (one, _) = enter(&mut sim, hero(1, Some(FIRE_CARD), Some(WATER_FAIRY), TOWN, (5, 5)));
    let lines = transform(&mut sim, one);
    assert_eq!(
        lines,
        [
            "msg 0 The fairy element is different than the SP element!",
            "guri 6 1 1 0 0"
        ]
    );
    assert!(player(&sim, 1).specialist.is_none());

    // The refused `sl 1` spent the bar: without the fairy now, a later `sl 1` needs a new bar.
    send(&mut sim, one, &["remove 10 0"]);
    assert!(player(&sim, 1).fight.specialist_bar.is_none(), "the bar is spent");
    assert!(send(&mut sim, one, &["sl 1"]).is_empty());
    assert!(
        player(&sim, 1).specialist.is_none(),
        "no transformation without a new bar"
    );

    // The fairy of the card's element, or none, fits.
    let (two, _) = enter(&mut sim, hero(2, Some(FIRE_CARD), Some(FIRE_FAIRY), TOWN, (6, 5)));
    transform(&mut sim, two);
    assert!(player(&sim, 2).specialist.is_some());
}

#[test]
fn transformed_a_fairy_of_another_element_cannot_be_worn() {
    let mut sim = game();
    let mut record = hero(1, Some(FIRE_CARD), None, TOWN, (5, 5));
    record.items.items.push((
        game_api::items::ItemPlace::Pocket(ids::Pocket::Equipment, 0),
        game_api::items::ItemInstance::new(ids::ItemInstanceId::new(99), WATER_FAIRY, 1),
    ));
    let (one, _) = enter(&mut sim, record);
    transform(&mut sim, one);
    let lines = send(&mut sim, one, &["wear 0 0"]);
    assert_eq!(lines, ["msg 0 The fairy element is different than the SP element!"]);
}

#[test]
fn sl_0_while_transformed_turns_back_and_the_cooldown_runs_its_10_seconds() {
    let mut sim = game();
    let (one, _) = enter(&mut sim, hero(1, Some(CARD), None, TOWN, (5, 5)));
    transform(&mut sim, one);
    let lines = send(&mut sim, one, &["sl 0"]);
    assert_eq!(with(&lines, "c_mode"), ["c_mode 1 1 0 0 0 0 100 0"]);
    assert_eq!(with(&lines, "guri"), ["guri 6 1 1 0 0"]);
    assert_eq!(
        with(&lines, "say"),
        ["say 1 1 11 Specialist transformation in cooldown: 10 sec."]
    );
    assert_eq!(lines.last().map(String::as_str), Some("sd 10"));
    assert!(player(&sim, 1).specialist.is_none());

    // The bar is refused while the cooldown runs, with its seconds.
    sim.advance(3_500).unwrap();
    sim.received(one).unwrap();
    assert_eq!(
        send(&mut sim, one, &["sl 0"]),
        ["msg 0 Specialist Card is in cooldown - 6 second(s)."]
    );

    sim.advance(6_500).unwrap();
    let lines = sim.received(one).unwrap();
    assert_eq!(
        lines,
        ["say 1 1 10 Specialist transformation cooldown finished.", "sd 0"]
    );
    assert!(with(&send(&mut sim, one, &["sl 0"]), "delay").len() == 1);
}

#[test]
fn a_skill_in_the_last_seconds_holds_the_bar_and_turning_back_silently() {
    let mut sim = game();
    let (one, _) = enter(&mut sim, hero(1, Some(CARD), None, FIELD, (14, 8)));
    send(&mut sim, one, &["u_s 0 3 1"]);
    // Within 2 s of a skill the bar does not start.
    assert!(with(&send(&mut sim, one, &["sl 0"]), "delay").is_empty());
}

#[test]
fn a_skill_still_cooling_down_refuses_at_the_end_of_the_bar() {
    let mut sim = game();
    let mut record = hero(1, Some(CARD), None, FIELD, (14, 8));
    record.progress.skills.push(LONG_COOLDOWN);
    let (one, _) = enter(&mut sim, record);
    // Skill 996 (cast 9) on monster 1 next to the hero: 60 s of cooldown, longer than both waits.
    let lines = send(&mut sim, one, &["u_s 9 3 1"]);
    assert_eq!(with(&lines, "su ").len(), 1, "it landed: {lines:?}");
    sim.advance(2_100).unwrap();
    sim.received(one).unwrap();
    assert!(
        player(&sim, 1).fight.cooldowns.iter().any(|c| c.ready > sim_now(&sim)),
        "still cooling down"
    );
    let lines = transform(&mut sim, one);
    assert_eq!(
        lines,
        ["msg 0 You need to wait until all cooldowns finish!", "guri 6 1 1 0 0"]
    );
    assert!(player(&sim, 1).specialist.is_none());
}

fn sim_now(sim: &testkit::sim::Simulator) -> game_api::GameTime {
    sim.shard(0).expect("one shard").now()
}

#[test]
fn taking_the_card_off_while_transformed_is_refused() {
    let mut sim = game();
    let (one, _) = enter(&mut sim, hero(1, Some(CARD), None, TOWN, (5, 5)));
    transform(&mut sim, one);
    let lines = send(&mut sim, one, &["remove 12 0"]);
    assert_eq!(lines, ["say 1 1 10 You can't change Specialist Card now!"]);
    assert!(player(&sim, 1).specialist.is_some());
}

#[test]
fn death_keeps_the_transformation_and_stops_the_drain() {
    let mut sim = game();
    let (one, _) = enter(&mut sim, hero(1, Some(CARD), None, FIELD, (14, 8)));
    transform(&mut sim, one);
    send(&mut sim, one, &["u_s 0 3 1"]);
    sim.advance(1_000).unwrap();
    assert!(
        player(&sim, 1)
            .specialist
            .as_ref()
            .is_some_and(|t| t.drain_at.is_some())
    );
    command(&mut sim, "player.kill", "player=Hero1");
    sim.advance(1_000).unwrap();
    let t = player(&sim, 1).specialist.as_deref().expect("still transformed");
    assert_eq!(t.drain_at, None);
}

#[test]
fn the_drain_takes_the_cards_points_each_second_while_fighting() {
    let mut sim = game();
    let (one, _) = enter(&mut sim, hero(1, Some(CARD), None, FIELD, (14, 8)));
    transform(&mut sim, one);
    let lines = send(&mut sim, one, &["u_s 0 3 1"]);
    let _ = lines;
    sim.advance(100).unwrap();
    let lines = sim.received(one).unwrap();
    assert_eq!(with(&lines, "scp"), ["scp 1"]);
    // The start shows the pool its first tick left.
    assert_eq!(with(&lines, "sp "), ["sp 0 5000 995 1000"]);
    let after_first = player(&sim, 1).progress().points.normal;
    assert_eq!(after_first, MAX_NORMAL - 5);
    sim.advance(4_000).unwrap();
    assert_eq!(player(&sim, 1).progress().points.normal, MAX_NORMAL - 5 * 5);
    let lines = sim.received(one).unwrap();
    assert_eq!(with(&lines, "sp "), ["sp 0 5000 975 1000"]);
    // 15 s after the skill the drain stops.
    sim.advance(11_000).unwrap();
    let lines = sim.received(one).unwrap();
    assert_eq!(with(&lines, "scp"), ["scp 0"]);
    let stop = lines.iter().position(|line| line == "scp 0").unwrap();
    assert!(
        lines.get(stop + 1).is_some_and(|line| line.starts_with("sp ")),
        "the stop shows the pool: {lines:?}"
    );
    assert!(
        player(&sim, 1)
            .specialist
            .as_ref()
            .is_some_and(|t| t.drain_at.is_none())
    );
}

/// A long drain shows the pool every 5 ticks, past the 255th tick too (no `sp` twice in a row when a counter wraps).
#[test]
fn a_long_drain_keeps_showing_the_pool_every_five_ticks() {
    let mut sim = game();
    let (one, _) = enter(&mut sim, hero(1, Some(CARD), None, FIELD, (14, 8)));
    transform(&mut sim, one);
    command(&mut sim, "sp.points", "normal=1000 additional=5000 player=Hero1");
    // 993 without a cell (on its caster) keeps the drain running.
    send(&mut sim, one, &["u_s 1 1 1"]);
    sim.advance(100).unwrap();
    sim.received(one).unwrap();
    let mut shown = Vec::new();
    for second in 1..=270 {
        if second % 10 == 0 {
            send(&mut sim, one, &["u_s 1 1 1"]);
        }
        sim.advance(1_000).unwrap();
        if !with(&sim.received(one).unwrap(), "sp ").is_empty() {
            shown.push(second);
        }
    }
    assert!(shown.windows(2).all(|w| w[1] - w[0] == 5), "{shown:?}");
    assert_eq!(shown.len(), 54, "{shown:?}");
}

#[test]
fn the_drain_takes_the_daily_points_then_the_additional_ones_then_turns_back() {
    let mut sim = game();
    let (one, _) = enter(&mut sim, hero(1, Some(CARD), None, FIELD, (14, 8)));
    command(&mut sim, "sp.points", "normal=3 additional=4 player=Hero1");
    transform(&mut sim, one);
    send(&mut sim, one, &["u_s 0 3 1"]);
    sim.advance(100).unwrap();
    // 5 taken: the 3 daily points, then 2 additional ones.
    let pool = player(&sim, 1).progress().points;
    assert_eq!((pool.normal, pool.additional), (0, 2));
    sim.advance(1_000).unwrap();
    let pool = player(&sim, 1).progress().points;
    assert_eq!((pool.normal, pool.additional), (0, 0));
    sim.received(one).unwrap();
    sim.advance(1_000).unwrap();
    let lines = sim.received(one).unwrap();
    assert!(lines.contains(&"msg 0 You have no SP points left! You can't transform now!".to_owned()));
    assert!(with(&lines, "sd 10").len() == 1);
    assert!(player(&sim, 1).specialist.is_none());
}

#[test]
fn a_new_day_refills_the_daily_points_online_and_at_entry() {
    let mut sim = game();
    let (one, _) = enter(&mut sim, hero(1, Some(CARD), None, TOWN, (5, 5)));
    command(&mut sim, "sp.points", "normal=100 player=Hero1");
    sim.received(one).unwrap();
    sim.change_day(testkit::sim::FIRST_DAY + 1);
    sim.advance(100).unwrap();
    assert_eq!(with(&sim.received(one).unwrap(), "sp "), ["sp 0 5000 1000 1000"]);
    assert_eq!(
        player(&sim, 1).progress().points.refilled_day,
        testkit::sim::FIRST_DAY + 1
    );

    // A character last refilled before today is refilled at its entry.
    let mut record = hero(2, None, None, TOWN, (6, 5));
    record.progress.points.normal = 7;
    record.progress.points.refilled_day = 0;
    let (_, lines) = enter(&mut sim, record);
    assert_eq!(with(&lines, "sp "), ["sp 0 5000 1000 1000"]);
}

#[test]
fn a_new_character_gets_the_content_maximum_at_its_first_entry() {
    // A new character's pool: the fixed 10,000, never refilled; the synthetic content's maximum is 1,000.
    let mut sim = game();
    let mut record = hero(1, None, None, TOWN, (5, 5));
    record.progress.points = game_api::PointPool::default();
    let (_, lines) = enter(&mut sim, record);
    assert_eq!(with(&lines, "sp "), ["sp 0 5000 1000 1000"]);
    assert_eq!(player(&sim, 1).progress().points.normal, 1000);
}

#[test]
fn a_balance_above_a_lowered_maximum_is_kept_at_the_refill() {
    // Refilled before (under a larger maximum): its balance above today's 1,000 stays.
    let mut sim = game();
    sim.change_day(testkit::sim::FIRST_DAY + 1);
    let mut record = hero(1, None, None, TOWN, (5, 5));
    record.progress.points.normal = 10_000;
    let (_, lines) = enter(&mut sim, record);
    assert_eq!(with(&lines, "sp "), ["sp 0 5000 10000 1000"]);
    let pool = player(&sim, 1).progress().points;
    assert_eq!((pool.normal, pool.refilled_day), (10_000, testkit::sim::FIRST_DAY + 1));
}

#[test]
fn a_first_refill_that_changes_only_the_day_is_saved_at_a_clean_logout() {
    // A pool never refilled, already at the maximum: the first refill only sets the day. The logout must still save
    // that day, or the next entry (here under a lowered maximum) takes it for a first refill and cuts the balance.
    let mut sim = game();
    let mut record = hero(1, None, None, TOWN, (5, 5));
    record.progress.points.refilled_day = 0;
    let (one, lines) = enter(&mut sim, record);
    assert_eq!(with(&lines, "sp "), ["sp 0 5000 1000 1000"]);
    sim.disconnect(one).unwrap();
    sim.advance(1_000).unwrap();
    let saved = sim.store_mut().get(ids::CharacterId::new(1)).unwrap().clone();
    assert_eq!(saved.progress.points.refilled_day, testkit::sim::FIRST_DAY);

    let mut lowered = testkit::sim::Simulator::with_game(lowered_maximum(), testkit::sim::SimConfig::default())
        .expect("the game registers");
    let (_, lines) = enter(&mut lowered, saved);
    assert_eq!(with(&lines, "sp "), ["sp 0 5000 1000 500"]);
    assert_eq!(player(&lowered, 1).progress().points.normal, MAX_NORMAL);
}

/// The test content with the daily maximum lowered to 500.
fn lowered_maximum() -> std::sync::Arc<content::Content> {
    let base = crate::support::content();
    let file = std::str::from_utf8(base.source().file("specialists.toml").expect("the file"))
        .expect("text")
        .replace("max_normal = 1000", "max_normal = 500");
    let mut changes = content::ChangeSet::new();
    changes.write("specialists.toml", file.into_bytes());
    std::sync::Arc::new(content::prepare(&base, changes).expect("it loads").into_content())
}

/// Hero 1 draining with `normal` and `additional` points: its first tick takes 5 (the card's cost); then a new day
/// starts on the tick its second drain tick is due. Its pool after that tick, and whether it is still transformed.
fn drain_across_a_new_day(normal: u32, additional: u32) -> (u32, u32, bool) {
    let mut sim = game();
    let (one, _) = enter(&mut sim, hero(1, Some(CARD), None, FIELD, (14, 8)));
    transform(&mut sim, one);
    command(
        &mut sim,
        "sp.points",
        &format!("normal={normal} additional={additional} player=Hero1"),
    );
    send(&mut sim, one, &["u_s 0 3 1"]);
    sim.advance(100).unwrap();
    let due = player(&sim, 1)
        .specialist
        .as_deref()
        .and_then(|t| t.drain_at)
        .expect("draining");
    // To the map tick before the second drain tick, then the day changes: the next map tick has both due.
    // The simulator's map tick (the shard's default, 100 ms).
    let tick = 100;
    sim.advance(due.millis_since(sim_now(&sim)) - tick).unwrap();
    sim.change_day(testkit::sim::FIRST_DAY + 1);
    sim.advance(tick).unwrap();
    let p = player(&sim, 1);
    let pool = p.progress().points;
    (pool.normal, pool.additional, p.specialist.is_some())
}

/// The first drain tick of a new day comes after the day's refill: it takes from the refilled daily points, not from
/// the additional ones, and does not turn back a player whose pools were empty before the refill.
///
/// Source: reference server, the daily refill at the day's start (00:01), before any later drain tick.
#[test]
fn the_first_tick_of_a_new_day_refills_before_it_drains() {
    assert_eq!(
        drain_across_a_new_day(5, 10),
        (MAX_NORMAL - 5, 10, true),
        "the refilled daily points pay, not the additional ones"
    );
    assert_eq!(
        drain_across_a_new_day(5, 0),
        (MAX_NORMAL - 5, 0, true),
        "both pools empty before the refill: no turning back"
    );
}

#[test]
fn a_logout_transformed_leaves_nothing_running() {
    let mut sim = game();
    let (one, _) = enter(&mut sim, hero(1, Some(CARD), None, FIELD, (14, 8)));
    transform(&mut sim, one);
    send(&mut sim, one, &["u_s 0 3 1"]);
    sim.advance(1_000).unwrap();
    sim.disconnect(one).unwrap();
    sim.advance(1_000).unwrap();
    assert!(sim.faults().next().is_none());
}

#[test]
fn sp_set_changes_the_worn_cards_progress() {
    let mut sim = game();
    let (one, _) = enter(&mut sim, hero(1, Some(CARD), None, TOWN, (5, 5)));
    let answer = command(&mut sim, "sp.set", "what=wings value=4 player=Hero1");
    assert_eq!(
        answer,
        "{\"player\":\"Hero1\",\"level\":1,\"xp\":0,\"points\":[0,0,0,0],\"wings\":4}"
    );
    let answer = command(&mut sim, "sp.set", "what=level value=45 player=Hero1");
    assert!(answer.starts_with("{\"player\":\"Hero1\",\"level\":45"), "{answer}");
    sim.received(one).unwrap();
    transform(&mut sim, one);
    // The wings' design shows in the look.
    let lines = send(&mut sim, one, &["sl 0"]);
    let _ = lines;
    let card = player(&sim, 1)
        .items()
        .worn_in(ids::EquipSlot::Specialist)
        .unwrap()
        .specialist();
    assert_eq!((card.level, card.wings), (45, 4));
}

/// `sp.set` on a transformed player's card shows at once: `wings` redraws the look (`c_mode` with the new design) and
/// swaps the wings' buffs (design 1: card 21; design 2: cards 4 and 21); `level` resends `lev` with the card's level.
#[test]
fn sp_set_on_a_transformed_card_refreshes_the_look_the_wings_and_lev() {
    let mut sim = game();
    let (one, _) = enter(&mut sim, hero(1, Some(CARD), None, TOWN, (5, 5)));
    command(&mut sim, "sp.set", "what=wings value=1 player=Hero1");
    transform(&mut sim, one);
    assert_eq!(cards(&sim, 1), [21]);

    command(&mut sim, "sp.set", "what=wings value=2 player=Hero1");
    let lines = sim.received(one).unwrap();
    assert_eq!(with(&lines, "c_mode"), ["c_mode 1 1 2 0 2 0 100 0"], "{lines:?}");
    let mut during = cards(&sim, 1);
    during.sort_unstable();
    assert_eq!(during, [4, 21], "design 2's buffs");

    command(&mut sim, "sp.set", "what=wings value=0 player=Hero1");
    sim.received(one).unwrap();
    assert!(cards(&sim, 1).is_empty(), "no wings, no buffs");

    command(&mut sim, "sp.set", "what=level value=7 player=Hero1");
    let lines = sim.received(one).unwrap();
    let lev = with(&lines, "lev ");
    assert_eq!(lev.len(), 1, "{lines:?}");
    assert_eq!(
        lev[0].split(' ').nth(3),
        Some("7"),
        "the card's level in the job fields"
    );
}

/// The buffs of a hero, by card.
fn cards(sim: &testkit::sim::Simulator, n: u64) -> Vec<u16> {
    player(sim, n)
        .effects
        .as_deref()
        .map(|effects| effects.buffs().iter().map(|buff| buff.card.get()).collect())
        .unwrap_or_default()
}

/// D114: a specialist change ends every buff but those kept on it (card 6 is `saved`, so kept); the wings' design
/// gives its buffs while transformed (synthetic `[wings]`: design 1 is card 21), ended on turning back.
#[test]
fn a_specialist_change_ends_the_buffs_not_kept_and_the_wings_give_theirs() {
    let mut sim = game();
    let (one, _) = enter(&mut sim, hero(1, Some(CARD), None, TOWN, (5, 5)));
    command(&mut sim, "sp.set", "what=wings value=1 player=Hero1");
    command(&mut sim, "buff.apply", "card=2 player=Hero1");
    command(&mut sim, "buff.apply", "card=6 player=Hero1");
    sim.received(one).unwrap();
    let mut before = cards(&sim, 1);
    before.sort_unstable();
    assert_eq!(before, [2, 6]);

    transform(&mut sim, one);
    let mut during = cards(&sim, 1);
    during.sort_unstable();
    assert_eq!(during, [6, 21]);

    send(&mut sim, one, &["sl 0"]);
    assert_eq!(cards(&sim, 1), [6]);
}

/// D114, `transformation.md` question 6 (settled): the wings' buffs last while transformed, not for their card's
/// duration (card 21: 5 s), and a death does not end them (it does not turn back); turning back does. A recording
/// carries the mark and replays.
///
/// Source: reference server, the wings' buffs (permanent, removed when the specialist is taken off).
#[test]
fn the_wings_buffs_last_while_transformed() {
    let mut sim = game();
    let (one, _) = enter(&mut sim, hero(1, Some(CARD), None, TOWN, (5, 5)));
    command(&mut sim, "sp.set", "what=wings value=1 player=Hero1");
    let lines = transform(&mut sim, one);
    assert!(
        lines.contains(&"bf 1 1 0.21.0 30".to_owned()),
        "no end shown: {lines:?}"
    );
    sim.shard_mut(0).unwrap().start_recording().unwrap();
    sim.advance(6_000).unwrap();
    assert_eq!(cards(&sim, 1), [21], "past the card's 5 s");
    let recording = sim.shard_mut(0).unwrap().stop_recording().unwrap();
    let text = recording.to_text();
    assert!(text.contains("/t"), "the mark recorded: {text}");
    let read = testkit::replay::Recording::from_text(&text).unwrap_or_else(|e| panic!("{e}"));
    testkit::replay::replay(&read, crate::support::content()).unwrap_or_else(|e| panic!("{e}"));

    command(&mut sim, "player.kill", "player=Hero1");
    assert_eq!(cards(&sim, 1), [21], "a death keeps them");
    // The forced revival comes on its own.
    for _ in 0..600 {
        if !player(&sim, 1).fight.is_dead() {
            break;
        }
        sim.advance(1_000).unwrap();
    }
    assert!(!player(&sim, 1).fight.is_dead(), "revived");
    assert!(player(&sim, 1).specialist.is_some(), "still transformed");
    sim.received(one).unwrap();
    send(&mut sim, one, &["sl 0"]);
    assert!(cards(&sim, 1).is_empty(), "turning back ends them");
}

/// D126: a reload that changes the worn card's look redraws the transformed player; one that makes it no longer a
/// player's card turns the player back (and the cooldown runs).
#[test]
fn a_reload_of_the_card_redraws_the_look_or_turns_back() {
    let mut sim = game();
    let (one, _) = enter(&mut sim, hero(1, Some(CARD), None, TOWN, (5, 5)));
    transform(&mut sim, one);
    // A skill on the card's quick bar (morph 2): the bars of morph 7 are empty.
    send(&mut sim, one, &["qset 1 0 2 1 0"]);
    let current = crate::support::content();
    let items = current.source().file("items/00.toml").unwrap();
    let text = std::str::from_utf8(items).unwrap();

    let looks = text.replacen(
        "id = 990\nname = 8\npocket = \"specialist\"\nkind = \"specialist\"\nslot = \"specialist\"\nmorph = 2",
        "id = 990\nname = 8\npocket = \"specialist\"\nkind = \"specialist\"\nslot = \"specialist\"\nmorph = 7",
        1,
    );
    assert_ne!(looks, text);
    let mut changes = content::ChangeSet::new();
    changes.write("items/00.toml", looks.clone().into_bytes());
    let (next, diff, _) = content::prepare(&current, changes).unwrap().into_parts();
    let current = std::sync::Arc::new(next);
    sim.commit_content(std::sync::Arc::clone(&current), std::sync::Arc::new(diff))
        .unwrap();
    assert_eq!(player(&sim, 1).specialist.as_deref().map(|t| t.morph), Some(7));
    let lines = sim.received(one).unwrap();
    assert_eq!(with(&lines, "c_mode"), ["c_mode 1 1 7 0 0 0 100 0"]);
    // Both quick bars again, those of the new morph.
    let bars = with(&lines, "qslot ");
    assert_eq!(bars.len(), 2, "{lines:?}");
    assert!(
        bars.iter().all(|bar| !bar.contains(" 1.1.0")),
        "morph 7's bars: {bars:?}"
    );
    assert!(sim.check_content().is_empty());

    let removed = looks.replacen("morph = 7", "morph = -1", 1);
    let mut changes = content::ChangeSet::new();
    changes.write("items/00.toml", removed.into_bytes());
    let (next, diff, _) = content::prepare(&current, changes).unwrap().into_parts();
    sim.commit_content(std::sync::Arc::new(next), std::sync::Arc::new(diff))
        .unwrap();
    assert!(player(&sim, 1).specialist.is_none());
    let lines = sim.received(one).unwrap();
    assert_eq!(with(&lines, "c_mode"), ["c_mode 1 1 0 0 0 0 100 0"]);
    assert_eq!(lines.last().map(String::as_str), Some("sd 10"));
}

/// Council R1-11: while transformed, `item.remove` takes no worn item, not only the card (the card's form reads the
/// whole worn set; `item.clear` refuses the worn items the same way). Turned back, it does.
#[test]
fn transformed_no_worn_item_is_removed_by_command() {
    let mut sim = game();
    let (one, _) = enter(&mut sim, hero(1, Some(FIRE_CARD), Some(FIRE_FAIRY), TOWN, (5, 5)));
    transform(&mut sim, one);
    assert!(player(&sim, 1).specialist.is_some());
    let caller = testkit::sim::CommandCaller::Operator;
    for args in [
        "pocket=worn slot=fairy player=Hero1",
        "pocket=worn slot=specialist player=Hero1",
    ] {
        let answer = sim.command(crate::support::CH1, "item.remove", args, caller).unwrap();
        assert_eq!(
            answer,
            Err(game_api::CommandError::Refused(
                "the player is transformed: turn back first"
            )),
            "{args}"
        );
    }
    let answer = sim
        .command(crate::support::CH1, "item.clear", "pocket=main player=Hero1", caller)
        .unwrap();
    assert!(answer.is_err(), "item.clear with the worn items: {answer:?}");
    send(&mut sim, one, &["sl 0"]);
    command(&mut sim, "item.remove", "pocket=worn slot=fairy player=Hero1");
}
