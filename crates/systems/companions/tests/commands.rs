//! `mate.add`, `mate.remove`, `mate.level` and the `Monsters` reconciler (`entities.md` §7, §8).

use crate::support::{
    PARTNER, TOWN, command, companion, content, enter, game, hero, hero_with, mate_of, mates_in, record, send,
    try_command, with,
};
use game_api::CompanionRef;
use game_api::items::{ItemInstance, ItemPlace};
use ids::{ItemInstanceId, ItemVnum, PartnerPart};

/// `mate.add` puts a companion in the lowest free slot of its kind, in the team when it may join (drawn next to its
/// owner), else in the kennel; past the limit it is refused. `mate.level` sets the level; `mate.remove` takes it away
/// (`out 2` when it stood on the map). A new companion starts with its sheet's maxima: monster 1 is of race 2, which the
/// synthetic tables lack (every constant 0), so `⌊9 / 2 + 15.5 × 3 + 40⌋` HP and `⌊5.25 × 3⌋` MP.
#[test]
fn the_commands_give_level_and_take_companions() {
    let mut sim = game();
    let (one, _) = enter(&mut sim, hero(1, TOWN, (5, 5), Vec::new()));
    let answer = command(&mut sim, "mate.add", "vnum=1 level=3 player=Hero1");
    let (pet, _) = mate_of(&sim, 0, 1, CompanionRef::pet(0)).expect("in the team, on the map");
    assert_eq!(
        answer,
        format!(
            "{{\"player\":\"Hero1\",\"kind\":\"pet\",\"slot\":0,\"vnum\":1,\"level\":3,\"xp\":0,\"loyalty\":1000,\"hp\":91,\"mp\":15,\
             \"in_team\":true,\"mate\":{pet}}}"
        )
    );
    let lines = sim.received(one).unwrap();
    assert_eq!(mates_in(&lines).len(), 1, "{lines:?}");
    assert_eq!(with(&lines, "pinit").len(), 1);

    let answer = command(&mut sim, "mate.add", "vnum=1 player=Hero1");
    assert!(
        answer.contains("\"slot\":1") && answer.contains("\"in_team\":false"),
        "{answer}"
    );
    assert!(
        try_command(&mut sim, "mate.add", "vnum=1 where=team player=Hero1")
            .unwrap_err()
            .contains("another of its kind")
    );
    for _ in 2..10 {
        command(&mut sim, "mate.add", "vnum=1 player=Hero1");
    }
    assert!(
        try_command(&mut sim, "mate.add", "vnum=1 player=Hero1")
            .unwrap_err()
            .contains("every slot")
    );
    assert!(try_command(&mut sim, "mate.add", "vnum=999 player=Hero1").is_err());
    assert!(try_command(&mut sim, "mate.add", "vnum=1 level=11 player=Hero1").is_err());
    let answer = command(&mut sim, "mate.add", "vnum=30 kind=partner player=Hero1");
    assert!(
        answer.contains("\"kind\":\"partner\"") && answer.contains("\"in_team\":true"),
        "{answer}"
    );

    sim.received(one).unwrap();
    let answer = command(&mut sim, "mate.level", "kind=pet slot=0 level=7 player=Hero1");
    assert!(answer.contains("\"level\":7"), "{answer}");
    let lines = sim.received(one).unwrap();
    assert_eq!(with(&lines, "sc_p 0 ").len(), 1, "{lines:?}");

    command(&mut sim, "mate.remove", "kind=pet slot=0 player=Hero1");
    let lines = sim.received(one).unwrap();
    assert_eq!(with(&lines, "out 2 "), [format!("out 2 {pet}")]);
    assert!(record(&sim, 0, 1, CompanionRef::pet(0)).is_none());
    assert!(try_command(&mut sim, "mate.remove", "kind=pet slot=0 player=Hero1").is_err());
}

/// A partner wearing equipment is not removed: its equipment is taken off first (task 6.5's rules).
#[test]
fn a_partner_wearing_equipment_is_not_removed() {
    let mut sim = game();
    let worn = (
        ItemPlace::Partner {
            mate: 0,
            part: PartnerPart::Weapon,
        },
        ItemInstance::new(ItemInstanceId::new(11), ItemVnum::new(1), 1),
    );
    let record_ = hero_with(
        1,
        TOWN,
        (5, 5),
        vec![companion(CompanionRef::partner(0), PARTNER, 5, false)],
        vec![worn],
    );
    enter(&mut sim, record_);
    let refused = try_command(&mut sim, "mate.remove", "kind=partner slot=0 player=Hero1").unwrap_err();
    assert!(refused.contains("equipment"), "{refused}");
    assert!(record(&sim, 0, 1, CompanionRef::partner(0)).is_some());
}

/// A reload that changes a team member's monster draws its mate again (`out 2`, `in 2`) and sends its window; one
/// that removes it sends the companion to the kennel (`out 2`), where it stays inert: it cannot be summoned.
#[test]
fn a_reload_of_the_companions_monster_redraws_or_sends_it_to_the_kennel() {
    let mut sim = game();
    let (one, _) = enter(&mut sim, hero(1, TOWN, (5, 5), Vec::new()));
    command(&mut sim, "mate.add", "vnum=33 player=Hero1");
    let (mate, _) = mate_of(&sim, 0, 1, CompanionRef::pet(0)).expect("on the map");
    sim.received(one).unwrap();

    let current = content();
    let text = String::from_utf8(current.source().file("monsters/00.toml").unwrap().to_vec()).unwrap();
    let block = text.find("id = 33").expect("monster 33");
    let speed = text[block..].find("speed = 10").expect("its speed") + block;
    let mut edited = text.clone();
    edited.replace_range(speed..speed + "speed = 10".len(), "speed = 12");
    let mut changes = content::ChangeSet::new();
    changes.write("monsters/00.toml", edited.clone().into_bytes());
    let prepared = content::prepare(&current, changes).expect("valid");
    let (next, diff, _) = prepared.into_parts();
    let next = std::sync::Arc::new(next);
    sim.commit_content(std::sync::Arc::clone(&next), std::sync::Arc::new(diff))
        .unwrap();
    let lines = sim.received(one).unwrap();
    assert_eq!(with(&lines, "out 2 "), [format!("out 2 {mate}")], "{lines:?}");
    assert_eq!(mates_in(&lines).len(), 1);
    assert_eq!(with(&lines, "cond 2 "), [format!("cond 2 {mate} 0 0 12")]);
    assert_eq!(with(&lines, "sc_p 0 ").len(), 1);
    assert!(sim.check_content().is_empty());

    // Monster 33 removed: the companion goes to the kennel, kept.
    let start = text.rfind("[[monster]]\nid = 33").expect("its block");
    let end = edited[start..].find("\n[[").map_or(edited.len(), |end| start + end + 1);
    let mut removed = edited.clone();
    removed.replace_range(start..end, "");
    let mut changes = content::ChangeSet::new();
    changes.write("monsters/00.toml", removed.into_bytes());
    let prepared = content::prepare(&next, changes).expect("valid");
    let (last, diff, _) = prepared.into_parts();
    sim.commit_content(std::sync::Arc::new(last), std::sync::Arc::new(diff))
        .unwrap();
    let lines = sim.received(one).unwrap();
    assert_eq!(with(&lines, "out 2 "), [format!("out 2 {mate}")], "{lines:?}");
    let kept = record(&sim, 0, 1, CompanionRef::pet(0)).expect("kept");
    assert!(!kept.in_team && kept.mate().is_none());
    assert!(sim.check_content().is_empty());
    let kennel = 0x7000_0000_u32 + 256;
    assert!(
        send(&mut sim, one, &[&format!("n_run 4 7 3 {kennel}")]).is_empty(),
        "inert"
    );
}
