//! `stats.get` and `stats.show` (`api.md` §3–§4) on a hero wearing the synthetic ring.

use crate::support::{entered, hero, item, operator};
use game_api::items::ItemPlace;
use ids::EquipSlot;
use system_stats::api::{CHAT_LINES, cut_to_chat};

#[test]
fn stats_get_lists_a_total_with_its_sources() {
    let (mut sim, _) = entered(vec![hero(1, 10, vec![(ItemPlace::Worn(EquipSlot::Ring), item(1, 30))])]);
    operator(&mut sim, "item.cellon", "slot=ring option=0 value=200 player=Hero1").unwrap();
    let answer = operator(&mut sim, "stats.get", "player=Hero1 stat=hp.max.flat").unwrap();
    assert!(answer.starts_with("{\"schema\":1,\"player\":\"Hero1\""), "{answer}");
    assert!(answer.contains("\"kind\":\"cellon\",\"line\":0"), "{answer}");
    assert!(answer.contains("\"value\":200"), "{answer}");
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
