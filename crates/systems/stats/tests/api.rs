//! `stats.get` and `stats.show` (`api.md` §3–§4) on a hero wearing the synthetic ring.

use crate::support::{entered, hero, item, operator};
use game_api::items::ItemPlace;
use ids::EquipSlot;
use system_stats::api::{CHAT_LINES, cut_to_chat};

#[test]
fn stats_get_lists_a_total_with_its_sources() {
    let (mut sim, _) = entered(vec![hero(1, 10, vec![(ItemPlace::Worn(EquipSlot::Ring), item(1, 30))])]);
    operator(&mut sim, "item.cellon", "slot=ring option=0 value=90 player=Hero1").unwrap();
    let answer = operator(&mut sim, "stats.get", "player=Hero1 stat=hp.max.flat").unwrap();
    assert!(answer.starts_with("{\"schema\":1,\"player\":\"Hero1\""), "{answer}");
    assert!(answer.contains("\"kind\":\"cellon\",\"line\":0"), "{answer}");
    assert!(answer.contains("\"value\":90"), "{answer}");
    assert!(answer.contains("\"id\":\"cellon.hp\""), "{answer}");
}

#[test]
fn stats_get_refuses_an_unknown_name_and_an_unknown_player() {
    let (mut sim, _) = entered(vec![hero(1, 1, Vec::new())]);
    assert!(operator(&mut sim, "stats.get", "player=Hero1 stat=nothing").is_err());
    assert!(operator(&mut sim, "stats.get", "player=Nobody").is_err());
}

#[test]
fn stats_show_answers_short_lines() {
    let (mut sim, _) = entered(vec![hero(1, 10, vec![(ItemPlace::Worn(EquipSlot::Ring), item(1, 30))])]);
    let answer = operator(&mut sim, "stats.show", "player=Hero1").unwrap();
    assert!(answer.starts_with("[\"Hero1 (adventurer 10): HP "), "{answer}");
    let one = operator(&mut sim, "stats.show", "player=Hero1 stat=attack.flat.all").unwrap();
    assert!(one.starts_with("[\"attack.flat.all = "), "{one}");
    assert!(one.contains("+5 ring effect 0: "), "{one}");
}

#[test]
fn chat_lines_are_cut_at_twenty_with_a_pointer_to_the_rest() {
    let mut lines: Vec<String> = (0..CHAT_LINES).map(|n| n.to_string()).collect();
    cut_to_chat(&mut lines);
    assert_eq!(lines.len(), CHAT_LINES, "twenty lines stay whole");
    assert_eq!(lines[CHAT_LINES - 1], "19");
    lines.push("20".to_owned());
    cut_to_chat(&mut lines);
    assert_eq!(lines.len(), CHAT_LINES);
    assert_eq!(lines[CHAT_LINES - 2], "18");
    assert_eq!(lines[CHAT_LINES - 1], "... (stats.get has all)");
}

/// Y11: a proc that counts only under a condition carries it as data, as a conditional stat does: the sword's effect
/// changed to BCard 30.3 (a card on the opponent, main weapon only).
#[test]
fn stats_get_gives_a_procs_condition() {
    let synthetic = crate::support::content();
    let items = synthetic.source().file("items/00.toml").expect("the items file");
    let text = std::str::from_utf8(items).unwrap().replacen(
        "effects = [{ bcard = \"25.1\", first = 4, second = 1, cast = 1 }]",
        "effects = [{ bcard = \"30.3\", first = 20, second = 1 }]",
        1,
    );
    let mut changes = content::ChangeSet::new();
    changes.write("items/00.toml", text.into_bytes());
    let content = content::prepare(&synthetic, changes)
        .expect("the sword's proc")
        .into_content();
    let (mut sim, _) = crate::support::entered_on(
        std::sync::Arc::new(content),
        vec![hero(1, 10, vec![(ItemPlace::Worn(EquipSlot::MainWeapon), item(1, 1))])],
    );
    let answer = operator(&mut sim, "stats.get", "player=Hero1").unwrap();
    let procs = &answer[answer.find("\"procs\":[").expect("procs")..];
    let procs = &procs[..procs.find("],\"states\"").expect("the end of procs")];
    assert!(procs.contains("\"condition\":{\"kind\":\"weapon.main\""), "{procs}");
}

/// Y15: `raw=yes` gives each bucket's sum before its bounds (`StatSheet::raw_bucket`), not the bounded total. (No
/// source today can push the one bounded bucket past its floor always-on: its sources all count in PvP only.)
#[test]
fn stats_get_raw_gives_each_buckets_uncapped_sum() {
    let (mut sim, _) = entered(vec![hero(1, 10, Vec::new())]);
    let answer = operator(&mut sim, "stats.get", "player=Hero1 stat=dmg.total.pvp_taken raw=yes").unwrap();
    assert!(
        answer.contains("{\"bucket\":\"dmg.total.pvp_taken\",\"stage\":\"TypeA\",\"total\":0,\"uncapped\":0,"),
        "{answer}"
    );
}
