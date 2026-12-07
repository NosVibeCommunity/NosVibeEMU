//! Companions in combat (`docs/spec/companions/combat.md`): `suctl` and its checks, monsters fighting back, death to
//! the kennel or a saver, regeneration, the experience share and a level up.

use crate::support::{
    CH1, FIELD, PET, command, enter, game, hero_with, mate_of, mates_in, record, send, server, with, world,
};
use game_api::items::{ItemInstance, ItemPlace};
use game_api::{Companion, CompanionRef, Entity};
use ids::{ItemInstanceId, ItemVnum, Pocket};
use testkit::sim::{CharacterRecord, Simulator};

/// A hero of `level` on the field at (14, 8) with `companions` and `items`.
fn hero_at(n: u64, level: u8, companions: Vec<Companion>, items: Vec<(ItemPlace, ItemInstance)>) -> CharacterRecord {
    let mut record = hero_with(n, FIELD, (14, 8), companions, items);
    record.level = level;
    record
}

/// A pet of level 3 in the team with `hp` HP.
fn pet(hp: u32) -> Companion {
    Companion::new(CompanionRef::pet(0), PET, 3, 0, 500, (hp, 50), None, true, 0)
}

/// `amount` of item `vnum` in the main pocket's slot `slot`.
fn stack(id: u64, vnum: u32, amount: u16, slot: u8) -> (ItemPlace, ItemInstance) {
    (
        ItemPlace::Pocket(Pocket::Main, slot),
        ItemInstance::new(ItemInstanceId::new(id), ItemVnum::new(vnum), amount),
    )
}

/// Spawns one monster of `vnum` that stands still next to Hero1; its client ID.
fn spawn(sim: &mut Simulator, vnum: u32) -> u32 {
    let answer = command(sim, "monster.spawn", &format!("vnum={vnum} moves=no player=Hero1"));
    let digits: String = answer
        .split_once("\"id\":")
        .map(|(_, rest)| rest.chars().take_while(char::is_ascii_digit).collect())
        .unwrap_or_default();
    digits.parse().unwrap_or_else(|_| panic!("{answer}"))
}

/// The HP of the monster known by `id` on Hero1's map.
fn monster_hp(sim: &Simulator, id: u32) -> Option<u32> {
    world(sim, 0)
        .instances()
        .flat_map(|(instance, _)| world(sim, 0).monsters(instance))
        .find(|(_, m)| m.client_id().get() == id)
        .map(|(_, m)| m.hp)
}

/// The cell of the monster known by `id` on Hero1's map.
fn monster_cell(sim: &Simulator, id: u32) -> content::CellPos {
    world(sim, 0)
        .instances()
        .flat_map(|(instance, _)| world(sim, 0).monsters(instance))
        .find(|(_, m)| m.client_id().get() == id)
        .map(|(_, m)| m.cell())
        .expect("the monster")
}

/// Leaves the pet alone with the monster: Hero1 teleported a few cells away (the first cell that takes it), the pet
/// ordered next to the monster, so the monster's nearest attacker is the pet.
fn isolate(sim: &mut Simulator, session: testkit::sim::SessionId, pet: u32, monster: u32) {
    let at = monster_cell(sim, monster);
    let moved = [(6, 0), (-6, 0), (0, 6), (0, -6), (5, 5), (-5, -5), (5, -5), (-5, 5)]
        .iter()
        .any(|&(dx, dy)| {
            let (Some(x), Some(y)) = (at.x.checked_add_signed(dx), at.y.checked_add_signed(dy)) else {
                return false;
            };
            sim.command(
                CH1,
                "player.teleport",
                &format!("x={x} y={y} player=Hero1"),
                testkit::sim::CommandCaller::Operator,
            )
            .unwrap()
            .is_ok()
        });
    assert!(moved, "the hero moved away");
    let placed = [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (-1, -1), (1, -1), (-1, 1)]
        .iter()
        .any(|&(dx, dy)| {
            let (Some(x), Some(y)) = (at.x.checked_add_signed(dx), at.y.checked_add_signed(dy)) else {
                return false;
            };
            sim.send(session, &[&format!("ptctl 2 1 {pet} {x} {y}")]).unwrap();
            mate_of(sim, 0, 1, CompanionRef::pet(0)).is_some_and(|(_, cell)| cell == content::CellPos::new(x, y))
        });
    assert!(placed, "the pet stands next to the monster");
    sim.received(session).unwrap();
}

/// `suctl` on a monster next to the pet: `eff 2 <pet> 5005` and `pst` to the owner, the hit (`su 2 <pet> 3 <monster>
/// 0 ...`) to the map, the monster's HP lower; a second order within the basic attack's cooldown does nothing.
///
/// Source: reference server, the `suctl` handler (the effect and life packet to the owner, the basic skill: number
/// 0, animation 11, its cooldown at most 10 tenths).
#[test]
fn suctl_lands_the_basic_attack_through_the_pipeline() {
    let mut sim = game();
    let (one, _) = enter(&mut sim, hero_at(1, 4, vec![pet(100)], Vec::new()));
    let monster = spawn(&mut sim, 31);
    sim.received(one).unwrap();
    let (id, _) = mate_of(&sim, 0, 1, CompanionRef::pet(0)).unwrap();
    let before = monster_hp(&sim, monster).unwrap();
    let lines = send(&mut sim, one, &[&format!("suctl 0 1 {id} 3 {monster}")]);
    assert_eq!(with(&lines, "eff 2 "), [format!("eff 2 {id} 5005")], "{lines:?}");
    assert_eq!(with(&lines, &format!("pst 2 {id} ")).len(), 1, "{lines:?}");
    let hits = with(&lines, &format!("su 2 {id} 3 {monster} 0 10 11 "));
    assert_eq!(hits.len(), 1, "{lines:?}");
    let landed = hits[0].split(' ').nth(13) != Some("1");
    if landed {
        assert!(monster_hp(&sim, monster).unwrap() < before);
    }
    // Within the cooldown: nothing.
    assert!(send(&mut sim, one, &[&format!("suctl 0 1 {id} 3 {monster}")]).is_empty());
    sim.advance(1_000).unwrap();
    sim.received(one).unwrap();
    let lines = send(&mut sim, one, &[&format!("suctl 0 1 {id} 3 {monster}")]);
    assert_eq!(with(&lines, &format!("su 2 {id} 3 {monster} ")).len(), 1, "{lines:?}");
}

/// The order's checks: another player's mate, a target out of reach, a player as the target, a pet without loyalty:
/// nothing.
#[test]
fn suctl_is_checked_against_the_servers_state() {
    let mut sim = game();
    let (one, _) = enter(&mut sim, hero_at(1, 4, vec![pet(100)], Vec::new()));
    let tired = Companion::new(CompanionRef::pet(0), PET, 3, 0, 0, (100, 50), None, true, 0);
    let (two, _) = enter(&mut sim, hero_at(2, 4, vec![tired], Vec::new()));
    let monster = spawn(&mut sim, 31);
    sim.received(one).unwrap();
    sim.received(two).unwrap();
    let (id, _) = mate_of(&sim, 0, 1, CompanionRef::pet(0)).unwrap();
    let (tired_id, _) = mate_of(&sim, 0, 2, CompanionRef::pet(0)).unwrap();
    // Another player's order.
    assert!(send(&mut sim, two, &[&format!("suctl 0 1 {id} 3 {monster}")]).is_empty());
    // A pet without loyalty never attacks.
    assert!(send(&mut sim, two, &[&format!("suctl 0 1 {tired_id} 3 {monster}")]).is_empty());
    // A player as the target (no PvP).
    assert!(send(&mut sim, one, &[&format!("suctl 0 1 {id} 1 2")]).is_empty());
    // Out of reach: the pet sent 10 cells away (basic range 1 + 3).
    send(&mut sim, one, &[&format!("ptctl 2 1 {id} 24 8")]);
    assert!(with(&send(&mut sim, one, &[&format!("suctl 0 1 {id} 3 {monster}")]), "su ").is_empty());
}

/// A monster hit by a pet turns on it: the pet (and its owner) join its attackers, and its hits land on the pet
/// (`su 3 <monster> 2 <pet>`), the owner getting the pet's `pst`.
///
/// Source: reference server, adding a mate target (the mate, its owner and the other team member) and the monster's
/// fight on its nearest target.
#[test]
fn a_monster_turns_on_the_pet_that_hit_it() {
    let mut sim = game();
    let (one, _) = enter(&mut sim, hero_at(1, 4, vec![pet(5000)], Vec::new()));
    let monster = spawn(&mut sim, 31);
    sim.received(one).unwrap();
    let (id, _) = mate_of(&sim, 0, 1, CompanionRef::pet(0)).unwrap();
    // The pet steps next to the monster, closer than its owner.
    send(&mut sim, one, &[&format!("suctl 0 1 {id} 3 {monster}")]);
    let key = record(&sim, 0, 1, CompanionRef::pet(0)).unwrap().mate().unwrap();
    let attackers: Vec<Entity> = world(&sim, 0)
        .instances()
        .flat_map(|(instance, _)| world(&sim, 0).monsters(instance))
        .find(|(_, m)| m.client_id().get() == monster)
        .map(|(key, _)| world(&sim, 0).attackers(key).iter().map(|a| a.entity).collect())
        .unwrap();
    assert!(attackers.contains(&Entity::Mate(key)), "{attackers:?}");
    assert!(
        attackers.iter().any(|a| matches!(a, Entity::Player(_))),
        "{attackers:?}"
    );
    sim.advance(20_000).unwrap();
    let lines = sim.received(one).unwrap();
    let on_someone = with(&lines, &format!("su 3 {monster} "));
    assert!(!on_someone.is_empty(), "{lines:?}");
}

/// A pet that dies without a saver goes to the kennel with the kennel's HP: `die 2`, the message, out of the team.
///
/// Source: reference server, the mate death event (no saver: "went back to Miniland", out of the team with 1 HP).
#[test]
fn a_fallen_pet_without_a_saver_goes_to_the_kennel() {
    let mut sim = server();
    let (one, _) = enter(&mut sim, hero_at(1, 4, vec![pet(100)], Vec::new()));
    let monster = spawn(&mut sim, 31);
    sim.received(one).unwrap();
    let (id, _) = mate_of(&sim, 0, 1, CompanionRef::pet(0)).unwrap();
    isolate(&mut sim, one, id, monster);
    send(&mut sim, one, &[&format!("suctl 0 1 {id} 3 {monster}")]);
    let mut lines = Vec::new();
    for _ in 0..120 {
        sim.advance(500).unwrap();
        lines.extend(sim.received(one).unwrap());
        if !record(&sim, 0, 1, CompanionRef::pet(0)).unwrap().in_team {
            break;
        }
    }
    assert_eq!(with(&lines, &format!("die 2 {id} ")).len(), 1, "{lines:?}");
    assert!(
        lines.iter().any(|line| line == "msg 0 NosMate went back to Miniland."),
        "{lines:?}"
    );
    assert!(lines.iter().any(|line| line == &format!("out 2 {id}")), "{lines:?}");
    let pet = record(&sim, 0, 1, CompanionRef::pet(0)).unwrap();
    assert!(!pet.in_team);
    assert_eq!((pet.hp, pet.mp), (1, 1));
    assert_eq!(mate_of(&sim, 0, 1, CompanionRef::pet(0)), None);
}

/// With an instant saver (1082) held, a fallen pet comes back next to its owner after 1.5 s with its full HP and MP,
/// the saver used up; with two delayed savers (1083) instead, after a minute with half.
///
/// Source: reference server, the guardian angels (back after 1.5 s with the maxima) and the delayed saver (back after
/// its delay with half); the synthetic `[revival]`.
#[test]
fn savers_bring_a_fallen_pet_back() {
    for (items, delay, percent) in [
        (vec![stack(900, 1082, 1, 0)], 1_500, 100),
        (vec![stack(900, 1083, 2, 0)], 60_000, 50),
    ] {
        let mut sim = server();
        let (one, _) = enter(&mut sim, hero_at(1, 4, vec![pet(100)], items));
        let monster = spawn(&mut sim, 31);
        sim.received(one).unwrap();
        let (id, _) = mate_of(&sim, 0, 1, CompanionRef::pet(0)).unwrap();
        isolate(&mut sim, one, id, monster);
        send(&mut sim, one, &[&format!("suctl 0 1 {id} 3 {monster}")]);
        let mut fell = Vec::new();
        for _ in 0..1200 {
            sim.advance(50).unwrap();
            let lines = sim.received(one).unwrap();
            if !with(&lines, &format!("die 2 {id} ")).is_empty() {
                fell = lines;
                break;
            }
        }
        assert!(!fell.is_empty(), "the pet fell");
        assert!(
            fell.iter().any(|line| line.starts_with("ivn 1 0.")),
            "the saver used: {fell:?}"
        );
        let down = record(&sim, 0, 1, CompanionRef::pet(0)).unwrap();
        assert!(down.in_team && down.hp == 0 && down.live.revival.is_some(), "{down:?}");
        // The monster away, so the pet is not hit again when it comes back.
        command(&mut sim, "monster.kill", "radius=20 player=Hero1");
        sim.advance(delay - 200).unwrap();
        assert_eq!(record(&sim, 0, 1, CompanionRef::pet(0)).unwrap().hp, 0, "not yet");
        sim.advance(400).unwrap();
        let lines = sim.received(one).unwrap();
        let back = record(&sim, 0, 1, CompanionRef::pet(0)).unwrap();
        assert!(back.is_alive() && back.live.revival.is_none(), "{lines:?}");
        assert_eq!(mates_in(&lines).len(), 1, "{lines:?}");
        // Its first gauges after it came back: the share of its maxima (it regenerates from then on).
        let (hp_max, _) = full_vitals(&sim);
        let (new_id, _) = mate_of(&sim, 0, 1, CompanionRef::pet(0)).unwrap();
        let gauges = with(&lines, &format!("pst 2 {new_id} 1 "));
        let hp: u32 = gauges[0].split(' ').nth(6).unwrap().parse().unwrap();
        assert_eq!(hp, (hp_max * percent / 100).max(1), "{lines:?}");
    }
}

/// The pet's sheet's HP and MP maxima.
fn full_vitals(sim: &Simulator) -> (u32, u32) {
    let key = record(sim, 0, 1, CompanionRef::pet(0)).unwrap().mate().unwrap();
    let vitals = world(sim, 0).mate_sheet(key).unwrap().vitals();
    (
        u32::try_from(vitals.hp_max).unwrap(),
        u32::try_from(vitals.mp_max).unwrap(),
    )
}

/// A hurt pet out of combat regenerates its `[regeneration] standing` HP every interval (the first at once), `pst` to
/// its owner each time.
#[test]
fn a_hurt_pet_regenerates() {
    let mut sim = game();
    let (one, _) = enter(&mut sim, hero_at(1, 4, vec![pet(10)], Vec::new()));
    sim.received(one).unwrap();
    let (id, _) = mate_of(&sim, 0, 1, CompanionRef::pet(0)).unwrap();
    // Once at the first tick, then every 2 s: 10 + 20 + 20.
    sim.advance(2_100).unwrap();
    let lines = sim.received(one).unwrap();
    assert_eq!(with(&lines, &format!("pst 2 {id} 1 ")).len(), 2, "{lines:?}");
    assert_eq!(record(&sim, 0, 1, CompanionRef::pet(0)).unwrap().hp, 50);
}

/// A kill by the pet is its owner's: the owner gets the monster's experience × the team's multiplier (pet alive:
/// 1.04, ⌈180 × 1.04⌉ = 188), the pet its share (180 × 0.05 = 9) into its table (level 3 needs 25: 20 + 9 levels it
/// up, 4 left), its loyalty + 100, its window again.
///
/// Source: reference server, the experience generation and the mate level up; the synthetic `[experience]`.
#[test]
fn the_pets_kill_shares_its_experience_and_levels_it_up() {
    let mut sim = game();
    let start = Companion::new(CompanionRef::pet(0), PET, 3, 20, 500, (5000, 50), None, true, 0);
    let (one, _) = enter(&mut sim, hero_at(1, 4, vec![start], Vec::new()));
    let monster = spawn(&mut sim, 31);
    sim.received(one).unwrap();
    let (id, _) = mate_of(&sim, 0, 1, CompanionRef::pet(0)).unwrap();
    let xp_before = crate::support::player(&sim, 1).progress().earned.level_xp;
    let mut lines = Vec::new();
    for _ in 0..400 {
        sim.send(one, &[&format!("suctl 0 1 {id} 3 {monster}")]).unwrap();
        sim.advance(1_000).unwrap();
        lines.extend(sim.received(one).unwrap());
        if monster_hp(&sim, monster).is_none_or(|hp| hp == 0) {
            break;
        }
    }
    assert_eq!(with(&lines, &format!("die 3 {monster} 2 {id}")).len(), 1, "{lines:?}");
    let pet = record(&sim, 0, 1, CompanionRef::pet(0)).unwrap();
    assert_eq!((pet.level, pet.xp, pet.loyalty), (4, 4, 600));
    assert!(lines.iter().any(|line| line.starts_with("sc_p ")), "{lines:?}");
    assert!(
        lines.iter().any(|line| line.starts_with("msg 0 Your NosMate ")),
        "{lines:?}"
    );
    let gained = crate::support::player(&sim, 1).progress().earned.level_xp - xp_before;
    assert_eq!(gained, 188);
}

/// A fallen pet waiting for its delayed saver stays where it fell when its owner walks far away: the follow check
/// skips dead mates (its revival places it next to its owner).
#[test]
fn a_fallen_pet_waiting_for_its_saver_is_not_brought_back() {
    let mut sim = server();
    let mut hero = hero_with(1, FIELD, (3, 2), vec![pet(100)], vec![stack(900, 1083, 2, 0)]);
    hero.level = 4;
    let (one, _) = enter(&mut sim, hero);
    let monster = spawn(&mut sim, 31);
    sim.received(one).unwrap();
    let (id, _) = mate_of(&sim, 0, 1, CompanionRef::pet(0)).unwrap();
    isolate(&mut sim, one, id, monster);
    send(&mut sim, one, &[&format!("suctl 0 1 {id} 3 {monster}")]);
    let mut fell = false;
    for _ in 0..1200 {
        sim.advance(50).unwrap();
        if !with(&sim.received(one).unwrap(), &format!("die 2 {id} ")).is_empty() {
            fell = true;
            break;
        }
    }
    assert!(fell, "the pet fell");
    command(&mut sim, "monster.kill", "radius=20 player=Hero1");
    let (_, down) = mate_of(&sim, 0, 1, CompanionRef::pet(0)).unwrap();
    command(&mut sim, "player.teleport", "x=29 y=17 player=Hero1");
    let owner = world(&sim, 0).players().find_map(|(_, p)| p.location()).unwrap().cell;
    assert!(rules::position::octile_distance(down, owner) >= 20);
    sim.received(one).unwrap();
    sim.advance(3_000).unwrap();
    let lines = sim.received(one).unwrap();
    assert_eq!(mate_of(&sim, 0, 1, CompanionRef::pet(0)).unwrap().1, down, "{lines:?}");
    assert!(with(&lines, &format!("tp 2 {id} ")).is_empty(), "{lines:?}");
}

/// `gop 6 0` turns the pets' automatic revival off: the message, `stat` with its option bit (64) at the next entry,
/// and a fallen pet goes to the kennel though its owner holds a saver; `gop 6 1` turns it on again.
///
/// Source: reference server, the character option handler (the flag and its message) and the `stat` generator
/// (`!IsPetAutoRelive ? 64`); the mate death event (the saver only with the option on).
#[test]
fn gop_turns_the_pets_automatic_revival_off() {
    let mut sim = server();
    let (one, _) = enter(&mut sim, hero_at(1, 4, vec![pet(100)], vec![stack(900, 1082, 1, 0)]));
    // The options are presence's (D158): the message, then `stat` with every option.
    let lines = send(&mut sim, one, &["gop 6 0"]);
    assert_eq!(lines[0], "msg 0 After death your NosMate will return to Miniland.");
    assert!(
        lines[1].starts_with("stat ") && option_bits(&lines[1]) & 64 != 0,
        "{lines:?}"
    );
    assert_eq!(lines.len(), 2);
    let auto = crate::support::player(&sim, 1).progress().auto_revive;
    assert!(!auto.pets && auto.partners);
    let lines = send(&mut sim, one, &["gop 7 0", "gop 7 1"]);
    assert_eq!(lines.len(), 4);

    let monster = spawn(&mut sim, 31);
    sim.received(one).unwrap();
    let (id, _) = mate_of(&sim, 0, 1, CompanionRef::pet(0)).unwrap();
    isolate(&mut sim, one, id, monster);
    send(&mut sim, one, &[&format!("suctl 0 1 {id} 3 {monster}")]);
    let mut fell = Vec::new();
    for _ in 0..1200 {
        sim.advance(50).unwrap();
        let lines = sim.received(one).unwrap();
        if !with(&lines, &format!("die 2 {id} ")).is_empty() {
            fell = lines;
            break;
        }
    }
    assert!(!fell.is_empty(), "the pet fell");
    assert!(
        !fell.iter().any(|line| line.starts_with("ivn 1 0.")),
        "no saver used: {fell:?}"
    );
    assert!(
        !record(&sim, 0, 1, CompanionRef::pet(0)).unwrap().in_team,
        "to the kennel"
    );

    sim.disconnect(one).unwrap();
    let again = sim.enter(crate::support::login(1, CH1)).unwrap();
    let lines = sim.received(again).unwrap();
    let stat = with(&lines, "stat ");
    assert!(stat.iter().all(|line| option_bits(line) & (64 | 128) == 64), "{stat:?}");
    assert!(!stat.is_empty());
}

/// The options of a `stat` line: its last field.
fn option_bits(line: &str) -> u32 {
    line.rsplit(' ').next().and_then(|bits| bits.parse().ok()).unwrap_or(0)
}

/// A pet that fell before its owner logged out comes back in when its owner enters (it had no mate then, so the entry
/// sent no `petski`): its revival puts its skill on the bar.
///
/// Source: reference server, the pet skill packets (sent whenever the pet stands with its owner).
#[test]
fn a_pet_revived_after_its_owners_entry_shows_its_skill() {
    let mut sim = game();
    let fallen = Companion::new(
        CompanionRef::pet(0),
        ids::MonsterVnum::new(40),
        1,
        0,
        500,
        (0, 50),
        None,
        true,
        0,
    );
    let (one, entry) = enter(&mut sim, hero_at(1, 4, vec![fallen], Vec::new()));
    assert!(with(&entry, "petski").is_empty(), "{entry:?}");
    sim.advance(1_000).unwrap();
    let lines = sim.received(one).unwrap();
    assert!(record(&sim, 0, 1, CompanionRef::pet(0)).unwrap().is_alive());
    assert_eq!(with(&lines, "petski"), ["petski 320 -1 -1"], "{lines:?}");
}

/// A pet whose monster skill buffs itself (synthetic monster 31, skill 208: card 4 on its user), ordered to attack a
/// monster: the skill lands on the pet, not on the monster (combat would refuse an enemy as its ally, and the pet
/// would have paid its cooldown for nothing).
///
/// Source: reference server, the `suctl` handler (the drawn skill executed by its own target kind).
#[test]
fn suctl_with_a_self_buff_skill_buffs_the_pet() {
    let mut sim = game();
    let buffer = Companion::new(
        CompanionRef::pet(0),
        ids::MonsterVnum::new(31),
        3,
        0,
        500,
        (100, 50),
        None,
        true,
        0,
    );
    let (one, _) = enter(&mut sim, hero_at(1, 4, vec![buffer], Vec::new()));
    let monster = spawn(&mut sim, 31);
    sim.received(one).unwrap();
    let (id, _) = mate_of(&sim, 0, 1, CompanionRef::pet(0)).unwrap();
    // Within the skill's reach (range 0 + 3) of the monster.
    let near = monster_cell(&sim, monster);
    send(&mut sim, one, &[&format!("ptctl 2 1 {id} {} {}", near.x + 1, near.y)]);
    let lines = send(&mut sim, one, &[&format!("suctl 0 1 {id} 3 {monster}")]);
    assert_eq!(with(&lines, &format!("su 2 {id} 2 {id} 208 ")).len(), 1, "{lines:?}");
    let key = record(&sim, 0, 1, CompanionRef::pet(0)).unwrap().mate().unwrap();
    let buffed = world(&sim, 0)
        .effects(Entity::Mate(key))
        .is_some_and(|effects| effects.get(ids::CardId::new(4)).is_some());
    assert!(buffed, "{lines:?}");
}

/// Whether Hero1 holds card `card`.
fn owner_holds(sim: &Simulator, card: u16) -> bool {
    let (key, _) = world(sim, 0).players().next().expect("Hero1");
    world(sim, 0)
        .effects(Entity::Player(key))
        .is_some_and(|effects| effects.get(ids::CardId::new(card)).is_some())
}

/// A pet brought back by its saver while its owner lies dead cannot give it its owner buff then (a dead holder takes
/// none); the owner's revival in place, on the same map, gives it.
///
/// Source: reference server, the pet buffs (on the owner while the pet is in the team and alive); the synthetic
/// `[[pet_buffs]]` (pet 40: card 21) and `[revive]` (the dialog after 1.5 s, free in place up to level 3).
#[test]
fn a_pet_revived_while_its_owner_is_dead_buffs_it_once_it_revives_in_place() {
    let mut sim = game();
    let skilled = Companion::new(
        CompanionRef::pet(0),
        ids::MonsterVnum::new(40),
        1,
        0,
        500,
        (100, 50),
        None,
        true,
        0,
    );
    let (one, _) = enter(&mut sim, hero_at(1, 3, vec![skilled], vec![stack(900, 1082, 1, 0)]));
    assert!(owner_holds(&sim, 21));
    command(&mut sim, "player.kill", "player=Hero1");
    command(&mut sim, "mate.kill", "kind=pet player=Hero1");
    assert!(!owner_holds(&sim, 21), "the fallen pet's buff ended");
    sim.advance(1_600).unwrap();
    assert!(
        record(&sim, 0, 1, CompanionRef::pet(0)).unwrap().is_alive(),
        "the saver brought it back"
    );
    assert!(!owner_holds(&sim, 21), "its dead owner took no buff");
    sim.received(one).unwrap();
    sim.send(one, &["revival 0"]).unwrap();
    let lines = sim.received(one).unwrap();
    assert_eq!(with(&lines, "revive "), ["revive 1 1 0"], "{lines:?}");
    assert!(owner_holds(&sim, 21), "{lines:?}");
}

/// A reload that lowers a pet's most HP (its monster's `hp` 40 → 20) cuts its HP to the new maximum, and its
/// regeneration never takes it past it.
///
/// Source: reference server, a mate's statistics refreshed (HP and MP within the maxima).
#[test]
fn a_reload_that_lowers_a_pets_maxima_cuts_its_hp() {
    let mut sim = game();
    let (one, _) = enter(&mut sim, hero_at(1, 4, vec![pet(1)], Vec::new()));
    sim.advance(20_000).unwrap();
    let (hp_max, _) = full_vitals(&sim);
    assert_eq!(
        record(&sim, 0, 1, CompanionRef::pet(0)).unwrap().hp,
        hp_max,
        "regenerated"
    );
    sim.received(one).unwrap();
    crate::support::reload(&mut sim, "monsters/00.toml", &[("hp = 40\n", "hp = 20\n")]);
    let (lower, _) = full_vitals(&sim);
    assert!(lower < hp_max);
    assert_eq!(record(&sim, 0, 1, CompanionRef::pet(0)).unwrap().hp, lower);
    sim.advance(4_100).unwrap();
    assert_eq!(record(&sim, 0, 1, CompanionRef::pet(0)).unwrap().hp, lower);
}

/// PR #20 review: a muted player cannot bypass the mute by speaking through their companion (`say_p`).
#[test]
fn muted_player_cannot_speak_through_companion() {
    let mut sim = game();
    let mut hero = hero_at(1, 4, vec![pet(500)], Vec::new());
    hero.progress.social.muted_until = Some(game_api::items::WallTime(4_102_444_800_000_000));
    let (one, _) = enter(&mut sim, hero);
    let (two, _) = enter(&mut sim, hero_at(2, 4, Vec::new(), Vec::new()));
    let mate_id = mate_of(&sim, 0, 1, CompanionRef::pet(0)).unwrap().0;
    sim.received(one).unwrap();
    sim.received(two).unwrap();
    let got = send(&mut sim, one, &[&format!("say_p {mate_id} hello")]);
    assert!(with(&sim.received(two).unwrap(), "say").is_empty());
    assert!(
        with(&got, "msg").iter().any(|line| line.contains("muted")),
        "owner is told they are muted: {got:?}"
    );
}
