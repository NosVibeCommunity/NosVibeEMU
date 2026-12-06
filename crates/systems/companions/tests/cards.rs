//! Partner cards and pet skills (`docs/spec/companions/partner-cards.md`): `psl` with its bar, turning back and the
//! cooldown, `ps_op` learning with a seeded rank, `u_ps` and `u_pet` checks and cooldowns, the owner buffs.

use crate::support::{PET, TOWN, command, companion, enter, enter_as, hero_with, mate_of, record, send, with, world};
use content::{Decimal, Rank};
use game_api::CompanionRef;
use game_api::items::{ItemInstance, ItemPlace, PartnerProgress, PartnerSkill};
use ids::{CardId, ItemInstanceId, ItemVnum, MonsterVnum, PartnerPart, SkillVnum};
use system_companions::cards::{rank_of_roll, ranked_card};
use testkit::sim::{Role, SessionId, Simulator};

/// The synthetic partner card (look 7, skills of upgrade type 5: 310, 311, 312; owner buff 21).
const CARD: u32 = 1055;
/// The synthetic pet with a skill (320) and an owner buff (21).
const SKILLED_PET: MonsterVnum = MonsterVnum::new(40);

/// A melee partner (monster 1) of level 5 in the team wearing the partner card with `progress`.
fn carded(progress: Option<PartnerProgress>, role: Role) -> (Simulator, SessionId, u32) {
    let mut sim = crate::support::game();
    let mut card = ItemInstance::new(ItemInstanceId::new(1), ItemVnum::new(CARD), 1);
    if let Some(progress) = progress {
        card.set_partner(progress);
    }
    let items = vec![(
        ItemPlace::Partner {
            mate: 0,
            part: PartnerPart::Specialist,
        },
        card,
    )];
    let partner = companion(CompanionRef::partner(0), PET, 5, true);
    let (session, _) = enter_as(&mut sim, hero_with(1, TOWN, (5, 5), vec![partner], items), role);
    let (id, _) = mate_of(&sim, 0, 1, CompanionRef::partner(0)).expect("the partner stands");
    (sim, session, id)
}

fn transformed(sim: &Simulator) -> bool {
    record(sim, 0, 1, CompanionRef::partner(0)).is_some_and(|r| r.live.transformed)
}

#[test]
fn psl_waits_for_its_bar_transforms_and_turns_back_with_a_cooldown() {
    let (mut sim, session, id) = carded(None, Role::GameMaster);
    assert!(
        send(&mut sim, session, &["psl 1"]).is_empty(),
        "no bar, no transformation"
    );
    let lines = send(&mut sim, session, &["psl 0"]);
    assert_eq!(with(&lines, "pdelay"), ["pdelay 5000 3 #psl^1"]);
    assert_eq!(with(&lines, "guri"), [format!("guri 2 2 {id}")]);
    sim.advance(4000).unwrap();
    // What came meanwhile (the partner's regeneration: task 6.6).
    sim.received(session).unwrap();
    assert!(send(&mut sim, session, &["psl 1"]).is_empty(), "the bar is not over");
    sim.advance(1000).unwrap();
    let lines = send(&mut sim, session, &["psl 1"]);
    assert!(transformed(&sim));
    assert_eq!(with(&lines, "c_mode 2"), [format!("c_mode 2 {id} 7 0 0")]);
    assert_eq!(with(&lines, "pski"), ["pski"]);
    assert_eq!(with(&lines, "sc_n").len(), 1);
    let ins = with(&lines, "in 2");
    assert_eq!(ins.len(), 1);
    assert!(ins[0].contains(" 7 "), "the card's form: {}", ins[0]);
    // The card's owner buff (card 21, the average rank at least 1).
    assert!(
        lines
            .iter()
            .any(|line| line.starts_with("bf 1 1 ") && line.contains(".21.")),
        "{lines:?}"
    );

    let lines = send(&mut sim, session, &["psl 0"]);
    assert!(!transformed(&sim));
    assert_eq!(with(&lines, "c_mode 2"), [format!("c_mode 2 {id} -1 0 0")]);
    assert_eq!(with(&lines, "dpski"), ["dpski 0"]);
    assert_eq!(with(&lines, "psd"), ["psd 30"]);
    assert!(
        lines
            .iter()
            .any(|line| line.ends_with("Partner Specialist transformation in cooldown: 30 sec."))
    );
    assert!(
        lines
            .iter()
            .any(|line| line.starts_with("bf 1 1 ") && line.contains(" 0.21.0 ")),
        "{lines:?}"
    );

    let lines = send(&mut sim, session, &["psl 0"]);
    assert!(
        lines
            .iter()
            .any(|line| line.ends_with("Partner Specialist Card is in cooldown - 30 sec."))
    );
    sim.advance(30_000).unwrap();
    let lines = send(&mut sim, session, &["psl 0"]);
    assert_eq!(with(&lines, "pdelay").len(), 1);
}

#[test]
fn psl_without_a_card_tells_the_owner() {
    let mut sim = crate::support::game();
    let partner = companion(CompanionRef::partner(0), PET, 5, true);
    let (session, _) = enter(&mut sim, hero_with(1, TOWN, (5, 5), vec![partner], Vec::new()));
    let lines = send(&mut sim, session, &["psl 0"]);
    assert!(
        lines
            .iter()
            .any(|line| line.ends_with("Your partner is not wearing a Specialist Card."))
    );
}

#[test]
fn ps_op_needs_agility_then_learns_the_slots_skill_at_a_seeded_rank() {
    let (mut sim, session, _) = carded(None, Role::Player);
    let lines = send(&mut sim, session, &["ps_op 0 0 0"]);
    assert!(
        lines
            .iter()
            .any(|line| line == "modal 1 Your partner needs more agility points!"),
        "{lines:?}"
    );
    command(&mut sim, "sp.set", "what=agility value=100 player=Hero1");
    let lines = send(&mut sim, session, &["ps_op 0 0 0"]);
    assert_eq!(with(&lines, "pdelay"), ["pdelay 5000 8 #ps_op^0^0^1"]);
    sim.advance(5000).unwrap();
    let lines = send(&mut sim, session, &["ps_op 0 0 1"]);
    assert!(
        lines
            .iter()
            .any(|line| line == "modal 1 Your partner has learned a new skill!"),
        "{lines:?}"
    );
    let progress = world(&sim, 0)
        .players()
        .find_map(|(_, p)| {
            p.items().get(ItemPlace::Partner {
                mate: 0,
                part: PartnerPart::Specialist,
            })
        })
        .map(ItemInstance::partner)
        .unwrap();
    assert_eq!(progress.agility, 0);
    let learned = progress.skills[0].expect("slot 0 learned");
    assert_eq!(learned.skill, SkillVnum::new(310));
    assert!((1..=7).contains(&learned.rank));
    assert!(progress.skills[1].is_none());
    // The slot learned already: nothing.
    assert!(with(&send(&mut sim, session, &["ps_op 0 0 0"]), "pdelay").is_empty());
}

#[test]
fn u_ps_needs_the_transformation_a_learned_skill_and_a_target_in_reach_then_cools_down() {
    let progress = PartnerProgress {
        agility: 0,
        skills: [
            Some(PartnerSkill {
                skill: SkillVnum::new(310),
                rank: 7,
            }),
            None,
            None,
        ],
    };
    let (mut sim, session, id) = carded(Some(progress), Role::GameMaster);
    command(&mut sim, "monster.spawn", "vnum=1 player=Hero1");
    let monster = {
        let w = world(&sim, 0);
        let instance = w.players().find_map(|(_, p)| p.instance()).unwrap();
        w.monsters(instance).next().unwrap().1.client_id().get()
    };
    let order = format!("u_ps {id} 3 {monster} 0 0 0");
    send(&mut sim, session, &[order.as_str()]);
    assert!(
        record(&sim, 0, 1, CompanionRef::partner(0))
            .unwrap()
            .live
            .skill_ready_at[0]
            .is_none(),
        "untransformed"
    );
    send(&mut sim, session, &["psl 0"]);
    sim.advance(5000).unwrap();
    let lines = send(&mut sim, session, &["psl 1"]);
    assert_eq!(with(&lines, "pski"), ["pski 310 "]);
    let ins = with(&lines, "in 2");
    assert!(ins[0].contains(" 310 0 0 4237 0 0 "), "rank S marker: {}", ins[0]);
    send(&mut sim, session, &[format!("u_ps {id} 3 {monster} 1 0 0").as_str()]);
    assert!(
        record(&sim, 0, 1, CompanionRef::partner(0))
            .unwrap()
            .live
            .skill_ready_at[1]
            .is_none(),
        "slot 1 empty"
    );
    send(&mut sim, session, &[order.as_str()]);
    let ready = record(&sim, 0, 1, CompanionRef::partner(0))
        .unwrap()
        .live
        .skill_ready_at[0];
    assert!(ready.is_some(), "the cooldown started");
    // Cooldown 30 tenths: psr when the tick finds it over.
    sim.advance(3500).unwrap();
    let lines = sim.received(session).unwrap();
    assert_eq!(with(&lines, "psr"), ["psr 0"]);
}

#[test]
fn a_pet_shows_its_skill_gives_its_owner_buffs_and_uses_its_skill() {
    let mut sim = crate::support::game();
    let pet = companion(CompanionRef::pet(0), SKILLED_PET, 1, true);
    let (session, lines) = enter(&mut sim, hero_with(1, TOWN, (5, 5), vec![pet], Vec::new()));
    assert_eq!(with(&lines, "petski"), ["petski 320 -1 -1"]);
    assert_eq!(with(&lines, "pet_cool2"), ["pet_cool2  0 0 0"]);
    assert!(
        lines
            .iter()
            .any(|line| line.starts_with("bf 1 1 ") && line.contains(".21.")),
        "{lines:?}"
    );
    let (id, _) = mate_of(&sim, 0, 1, CompanionRef::pet(0)).unwrap();
    command(&mut sim, "monster.spawn", "vnum=1 player=Hero1");
    let monster = {
        let w = world(&sim, 0);
        let instance = w.players().find_map(|(_, p)| p.instance()).unwrap();
        w.monsters(instance).next().unwrap().1.client_id().get()
    };
    send(&mut sim, session, &[format!("u_pet {id} 3 {monster} 0").as_str()]);
    assert!(record(&sim, 0, 1, CompanionRef::pet(0)).unwrap().live.skill_ready_at[0].is_some());
    sim.advance(5500).unwrap();
    assert_eq!(with(&sim.received(session).unwrap(), "petsr"), ["petsr 0"]);
}

#[test]
fn a_rank_roll_falls_on_the_running_sum_of_chances() {
    let rank = |rank, chance| Rank {
        rank,
        chance,
        scale: Decimal::from_ten_thousandths(Decimal::ONE),
    };
    let ranks = [rank(1, 10), rank(2, 15), rank(3, 30)];
    assert_eq!(rank_of_roll(&ranks, 0), 1);
    assert_eq!(rank_of_roll(&ranks, 9), 1);
    assert_eq!(rank_of_roll(&ranks, 10), 2);
    assert_eq!(rank_of_roll(&ranks, 24), 2);
    assert_eq!(rank_of_roll(&ranks, 25), 3);
    assert_eq!(rank_of_roll(&ranks, 54), 3);
}

#[test]
fn a_ranked_buff_is_its_card_plus_the_rank_from_the_ranked_cards_on() {
    let content = crate::support::content();
    let rules = content.companions();
    // `ranked_buffs_from` 2000 in the synthetic tables.
    assert_eq!(ranked_card(CardId::new(2000), 7, rules), CardId::new(2006));
    assert_eq!(ranked_card(CardId::new(2010), 1, rules), CardId::new(2010));
    assert_eq!(ranked_card(CardId::new(1999), 7, rules), CardId::new(1999));
}

#[test]
fn stats_get_and_show_answer_with_a_partners_own_sheet() {
    let (mut sim, _, _) = carded(None, Role::GameMaster);
    let answer = command(&mut sim, "stats.get", "player=Hero1 mate=partner");
    assert!(
        answer.contains("\"mate\":\"partner\",\"monster\":1,\"level\":5"),
        "{answer}"
    );
    assert!(
        answer.contains("\"kind\":\"companion\",\"monster\":1,\"level\":5"),
        "{answer}"
    );
    let lines = command(&mut sim, "stats.show", "player=Hero1 mate=partner");
    assert!(lines.contains("Hero1's partner (monster 1, level 5): HP "), "{lines}");
    assert!(crate::support::try_command(&mut sim, "stats.get", "player=Hero1 mate=pet").is_err());
}

/// Transforms the carded partner of `session` (its bar over).
fn transform(sim: &mut Simulator, session: SessionId) -> Vec<String> {
    send(sim, session, &["psl 0"]);
    sim.advance(5000).unwrap();
    send(sim, session, &["psl 1"])
}

/// A transformed partner's sheet takes its card's resistances and speed (water 7, speed 2 in the synthetic card), as a
/// transformed player's does.
///
/// Source: reference server, the mate's statistics (a used card's resistances with the worn items', its speed with
/// the mate's).
#[test]
fn a_transformed_partners_sheet_takes_its_cards_resistances_and_speed() {
    let (mut sim, session, _) = carded(None, Role::GameMaster);
    let sheet = |sim: &Simulator| {
        let key = record(sim, 0, 1, CompanionRef::partner(0)).unwrap().mate().unwrap();
        let sheet = world(sim, 0).mate_sheet(key).unwrap();
        (sheet.defence().resistances[1], sheet.vitals().speed)
    };
    let (water, speed) = sheet(&sim);
    transform(&mut sim, session);
    assert!(transformed(&sim));
    assert_eq!(sheet(&sim), (water + 7, speed + 2));
}

/// A transformed partner's basic attack shows its card's attack effect, found by the card's look (item `morph` 7), not
/// its skills' upgrade type (`specialist.morph` 5): `su`'s effect is 4000.
///
/// Source: reference server, the `suctl` handler (the effect by the card item's morph).
#[test]
fn a_transformed_partners_basic_attack_shows_the_effect_of_its_cards_look() {
    let (mut sim, session, id) = carded(None, Role::GameMaster);
    let lines = transform(&mut sim, session);
    assert_eq!(with(&lines, "c_mode 2"), [format!("c_mode 2 {id} 7 0 0")]);
    let answer = command(&mut sim, "monster.spawn", "vnum=31 moves=no player=Hero1");
    let monster: String = answer
        .split_once("\"id\":")
        .map(|(_, rest)| rest.chars().take_while(char::is_ascii_digit).collect())
        .unwrap();
    sim.received(session).unwrap();
    let lines = send(&mut sim, session, &[&format!("suctl 0 1 {id} 3 {monster}")]);
    let hits = with(&lines, &format!("su 2 {id} 3 {monster} 0 "));
    assert_eq!(hits.len(), 1, "{lines:?}");
    assert_eq!(hits[0].split(' ').nth(8), Some("4000"), "{}", hits[0]);
}

/// A transformed partner sent back turns back without being drawn again: one `out 2`, no `c_mode`, no `in 2`, its
/// window and the party list once; its card's cooldown starts and its card skills leave the bar.
///
/// Source: reference server, the mate leave team event (the mate off the map, then its card taken off).
#[test]
fn a_transformed_partner_sent_back_leaves_without_flashing_back() {
    let (mut sim, session, id) = carded(None, Role::GameMaster);
    transform(&mut sim, session);
    send(&mut sim, session, &[&format!("n_run 4 5 3 {id}")]);
    sim.advance(3_000).unwrap();
    sim.received(session).unwrap();
    let lines = send(&mut sim, session, &[&format!("n_run 4 6 3 {id}")]);
    assert!(!transformed(&sim));
    assert_eq!(with(&lines, "out "), [format!("out 2 {id}")], "{lines:?}");
    assert!(with(&lines, "c_mode").is_empty(), "{lines:?}");
    assert!(with(&lines, "in 2").is_empty(), "{lines:?}");
    assert_eq!(with(&lines, "sc_n").len(), 1, "{lines:?}");
    assert_eq!(with(&lines, "pinit").len(), 1, "{lines:?}");
    assert_eq!(with(&lines, "dpski"), ["dpski 0"]);
    assert_eq!(with(&lines, "psd"), ["psd 30"]);
}

/// A card whose slots learned `skills` (each at its rank).
fn learned(skills: [Option<(u16, u8)>; 3]) -> PartnerProgress {
    PartnerProgress {
        agility: 0,
        skills: skills.map(|skill| {
            skill.map(|(skill, rank)| PartnerSkill {
                skill: SkillVnum::new(skill),
                rank,
            })
        }),
    }
}

/// Spawns a monster of `vnum` that stands still next to Hero1; its client ID and cell.
fn still_monster(sim: &mut Simulator, vnum: u32) -> (u32, content::CellPos) {
    let answer = command(sim, "monster.spawn", &format!("vnum={vnum} moves=no player=Hero1"));
    let id: u32 = answer
        .split_once("\"id\":")
        .map(|(_, rest)| rest.chars().take_while(char::is_ascii_digit).collect::<String>())
        .and_then(|digits| digits.parse().ok())
        .unwrap_or_else(|| panic!("{answer}"));
    let w = world(sim, 0);
    let cell = w
        .instances()
        .flat_map(|(instance, _)| w.monsters(instance))
        .find(|(_, m)| m.client_id().get() == id)
        .map(|(_, m)| m.cell())
        .unwrap();
    (id, cell)
}

/// The monster known by `id`: its HP and the cards it runs.
fn monster_state(sim: &Simulator, id: u32) -> (u32, Vec<u16>) {
    let w = world(sim, 0);
    let (key, m) = w
        .instances()
        .flat_map(|(instance, _)| w.monsters(instance))
        .find(|(_, m)| m.client_id().get() == id)
        .unwrap();
    let cards = w
        .effects(game_api::Entity::Monster(key))
        .map(|effects| effects.buffs().iter().map(|buff| buff.card.get()).collect())
        .unwrap_or_default();
    (m.hp, cards)
}

/// A walkable cell next to `cell` in the town, other than `cell`.
fn beside(cell: content::CellPos) -> content::CellPos {
    let content = crate::support::content();
    let grid = content
        .view::<system_companions::Reads>()
        .grid(crate::support::TOWN)
        .unwrap();
    [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (-1, 1), (1, -1), (-1, -1)]
        .iter()
        .filter_map(|&(dx, dy)| {
            Some(content::CellPos::new(
                cell.x.checked_add_signed(dx)?,
                cell.y.checked_add_signed(dy)?,
            ))
        })
        .find(|&to| grid.is_walkable(to))
        .unwrap()
}

/// A target-only dash (skill 313, area 0) moves the partner to its cell, then hits the monster it was aimed at: `mv 2`
/// to the cell, `su` from the partner to the monster naming the cell.
///
/// Source: reference server, `u_ps` (the dash's cell and its target checked together, the skill executed on the
/// target from the new position).
#[test]
fn a_target_only_dash_lands_on_its_cell_and_hits_its_monster() {
    let (mut sim, session, id) = carded(Some(learned([Some((313, 4)), None, None])), Role::GameMaster);
    transform(&mut sim, session);
    let (monster, at) = still_monster(&mut sim, 31);
    let cell = beside(at);
    sim.received(session).unwrap();
    let lines = send(
        &mut sim,
        session,
        &[&format!("u_ps {id} 3 {monster} 0 {} {}", cell.x, cell.y)],
    );
    assert_eq!(
        with(&lines, "mv 2 "),
        [format!("mv 2 {id} {} {} 12", cell.x, cell.y)],
        "{lines:?}"
    );
    let hits = with(&lines, &format!("su 2 {id} 3 {monster} 313 "));
    assert_eq!(hits.len(), 1, "{lines:?}");
    let words: Vec<&str> = hits[0].split(' ').collect();
    assert_eq!(
        (words[9], words[10]),
        (&*cell.x.to_string(), &*cell.y.to_string()),
        "{}",
        hits[0]
    );
    assert_eq!(mate_of(&sim, 0, 1, CompanionRef::partner(0)).unwrap().1, cell);
}

/// A debuff skill (314) deals no damage: `su` without damage (`-1`) on its monster, and its card lands there at the
/// skill's rank (card 2000 at rank 7: 2006).
///
/// Source: reference server, a skill's execution by what it affects (a debuff for enemies: its BCards, no damage); a
/// partner skill's buff BCard by its rank (the card + rank − 1 from 2000 on).
#[test]
fn a_debuff_skill_deals_no_damage_and_lands_its_card_at_its_rank() {
    let (mut sim, session, id) = carded(Some(learned([None, Some((314, 7)), None])), Role::GameMaster);
    transform(&mut sim, session);
    let (monster, _) = still_monster(&mut sim, 31);
    let (hp, _) = monster_state(&sim, monster);
    sim.received(session).unwrap();
    let lines = send(&mut sim, session, &[&format!("u_ps {id} 3 {monster} 1 0 0")]);
    let hits = with(&lines, &format!("su 2 {id} 3 {monster} 314 "));
    assert_eq!(hits.len(), 1, "{lines:?}");
    let words: Vec<&str> = hits[0].split(' ').collect();
    assert_eq!((words[13], words[14]), ("0", "-1"), "damage 0, mode -1: {}", hits[0]);
    assert_eq!(monster_state(&sim, monster), (hp, vec![2006]));
}

/// A skill that buffs allies (315) goes to the ally it was aimed at (its owner here): `su` without damage on it, its
/// card on it; aimed at a monster, it is refused.
///
/// Source: reference server, `u_ps` (a skill that buffs a selected ally goes to a friendly player, pet or partner,
/// never an enemy).
#[test]
fn an_ally_buff_skill_lands_on_its_owner() {
    let (mut sim, session, id) = carded(Some(learned([None, None, Some((315, 4))])), Role::GameMaster);
    transform(&mut sim, session);
    let (monster, _) = still_monster(&mut sim, 31);
    sim.received(session).unwrap();
    send(&mut sim, session, &[&format!("u_ps {id} 3 {monster} 2 0 0")]);
    let ready = |sim: &Simulator| record(sim, 0, 1, CompanionRef::partner(0)).unwrap().live.skill_ready_at[2];
    assert!(ready(&sim).is_none(), "an enemy is refused");
    let lines = send(&mut sim, session, &[&format!("u_ps {id} 1 1 2 0 0")]);
    assert_eq!(with(&lines, &format!("su 2 {id} 1 1 315 ")).len(), 1, "{lines:?}");
    assert!(
        lines
            .iter()
            .any(|line| line.starts_with("bf 1 1 ") && line.contains(".4.")),
        "{lines:?}"
    );
    assert!(ready(&sim).is_some());
}

/// `u_ps` is refused before anything is paid (no cooldown, no MP) for a resting partner, a partner held from
/// attacking (then its `cond 2`), or an invisible owner.
///
/// Source: reference server, `u_ps` (its checks before the MP is paid: sitting, `CanAttack`, the owner invisible).
#[test]
fn u_ps_refuses_before_paying() {
    let (mut sim, session, id) = carded(Some(learned([Some((310, 4)), None, None])), Role::GameMaster);
    transform(&mut sim, session);
    let (monster, _) = still_monster(&mut sim, 31);
    let order = format!("u_ps {id} 3 {monster} 0 0 0");
    let state = |sim: &Simulator| {
        let r = record(sim, 0, 1, CompanionRef::partner(0)).unwrap();
        (r.live.skill_ready_at[0], r.mp)
    };
    let before = state(&sim);
    assert!(before.0.is_none());

    send(&mut sim, session, &[&format!("rest 1 2 {id}")]);
    assert!(with(&send(&mut sim, session, &[order.as_str()]), "su ").is_empty());
    assert_eq!(state(&sim), before, "resting");
    send(&mut sim, session, &[&format!("rest 1 2 {id}")]);

    command(&mut sim, "buff.apply", "card=7 mate=partner player=Hero1");
    sim.received(session).unwrap();
    // The buff's sheet cuts its MP to its maxima.
    let before = state(&sim);
    let lines = send(&mut sim, session, &[order.as_str()]);
    assert!(with(&lines, "su ").is_empty(), "{lines:?}");
    assert_eq!(with(&lines, &format!("cond 2 {id} 1 0 ")).len(), 1, "{lines:?}");
    assert_eq!(state(&sim), before, "held");
    command(&mut sim, "buff.apply", "card=clear mate=partner player=Hero1");

    command(&mut sim, "player.invisible", "state=on player=Hero1");
    assert!(with(&send(&mut sim, session, &[order.as_str()]), "su ").is_empty());
    assert_eq!(state(&sim), before, "invisible");
    command(&mut sim, "player.invisible", "state=off player=Hero1");
    assert_eq!(with(&send(&mut sim, session, &[order.as_str()]), "su ").len(), 1);
}

/// A card meets a partner's own element and debuff resistance, from its sheet: a water card (27) is refused on the
/// partner of a monster without one and lands once its water card transformed it; under a ward (26, every bad card
/// resisted) a bad card is resisted.
///
/// Source: reference server, the buff add handler (an elemental card only on a holder of its element, the "never bad
/// effect" chances), applied to every battle entity, mates included.
#[test]
fn a_cards_element_and_resistance_meet_the_partners_sheet() {
    let (mut sim, session, _) = carded(None, Role::GameMaster);
    let apply =
        |sim: &mut Simulator, card: u16| command(sim, "buff.apply", &format!("card={card} mate=partner player=Hero1"));
    assert!(apply(&mut sim, 27).contains("refused"));
    transform(&mut sim, session);
    assert!(apply(&mut sim, 27).contains("landed"));
    assert!(apply(&mut sim, 26).contains("landed"));
    assert!(apply(&mut sim, 1).contains("resisted"));
}

/// A partner's `pst` lists its running buffs (`<card>.<caster level>` each, then a space).
///
/// Source: reference server, the mate `pst` generator (every buff, its card and its caster's level).
#[test]
fn a_partners_gauges_list_its_buffs() {
    let (mut sim, session, id) = carded(None, Role::GameMaster);
    sim.received(session).unwrap();
    command(&mut sim, "buff.apply", "card=4 mate=partner player=Hero1");
    let lines = sim.received(session).unwrap();
    let gauges = with(&lines, &format!("pst 2 {id} "));
    assert_eq!(gauges.len(), 1, "{lines:?}");
    assert!(gauges[0].ends_with(" 0 0 0 4.30 "), "{}", gauges[0]);
}

/// A skill's effect that gives back a share of its caster's most HP reads a partner's HP and maxima: skill 315 gives
/// its partner 10 % of its most HP back (after a poison took 30).
///
/// Source: reference server, a skill's BCards on its caster (HP in percent of the caster's maximum).
#[test]
fn a_skills_share_of_most_hp_reads_the_partners_pools() {
    let (mut sim, session, id) = carded(Some(learned([None, None, Some((315, 4))])), Role::GameMaster);
    transform(&mut sim, session);
    command(&mut sim, "buff.apply", "card=24 mate=partner player=Hero1");
    let hp = record(&sim, 0, 1, CompanionRef::partner(0)).unwrap().hp;
    let key = record(&sim, 0, 1, CompanionRef::partner(0)).unwrap().mate().unwrap();
    let hp_max = u32::try_from(world(&sim, 0).mate_sheet(key).unwrap().vitals().hp_max).unwrap();
    assert!(hp < hp_max, "{hp} of {hp_max}");
    send(&mut sim, session, &[&format!("u_ps {id} 1 1 2 0 0")]);
    let after = record(&sim, 0, 1, CompanionRef::partner(0)).unwrap().hp;
    assert_eq!(after, (hp + (hp_max / 10).max(1)).min(hp_max));
}

/// The cards Hero1 runs, and whether each lasts while a companion grants it.
fn owner_cards(sim: &Simulator) -> Vec<(u16, bool)> {
    let w = world(sim, 0);
    let key = w.player_by_character(ids::CharacterId::new(1)).unwrap();
    w.effects(game_api::Entity::Player(key))
        .map(|effects| {
            effects
                .buffs()
                .iter()
                .map(|buff| (buff.card.get(), buff.while_companion))
                .collect()
        })
        .unwrap_or_default()
}

/// A team pet's owner buff (pet 40: card 21, a 5 s card) lasts while the pet stays: past the card's time, never
/// saved; it ends when the pet is sent back. A reload of the companion tables that names another card swaps it.
///
/// Source: reference server, the pet buffs (`BuffFlag.PET`: no duration, removed when the pet leaves the team).
#[test]
fn a_pets_owner_buff_lasts_while_the_pet_stays() {
    let mut sim = crate::support::game();
    let pet = companion(CompanionRef::pet(0), SKILLED_PET, 1, true);
    let (session, _) = enter(&mut sim, hero_with(1, TOWN, (5, 5), vec![pet], Vec::new()));
    assert_eq!(owner_cards(&sim), [(21, true)]);
    sim.advance(6_000).unwrap();
    assert_eq!(owner_cards(&sim), [(21, true)], "past the card's 5 s");
    assert!(crate::support::player(&sim, 1).progress().buffs.is_empty(), "not saved");

    let current = crate::support::content();
    let text = String::from_utf8(current.source().file("companions.toml").unwrap().to_vec()).unwrap();
    let edited = text.replacen("pet = 40\ncards = [21]", "pet = 40\ncards = [22]", 1);
    assert_ne!(edited, text);
    let mut changes = content::ChangeSet::new();
    changes.write("companions.toml", edited.into_bytes());
    let (next, diff, _) = content::prepare(&current, changes).expect("valid").into_parts();
    sim.commit_content(std::sync::Arc::new(next), std::sync::Arc::new(diff))
        .unwrap();
    assert_eq!(owner_cards(&sim), [(22, true)], "swapped by the reload");
    assert!(sim.check_content().is_empty());

    let (id, _) = mate_of(&sim, 0, 1, CompanionRef::pet(0)).unwrap();
    send(&mut sim, session, &[&format!("n_run 4 5 3 {id}")]);
    sim.advance(3_000).unwrap();
    send(&mut sim, session, &[&format!("n_run 4 6 3 {id}")]);
    assert!(owner_cards(&sim).is_empty(), "sent back");
}

/// A transformed partner's card buff for its owner lasts while it stays transformed, and ends when it turns back.
///
/// Source: reference server, the partner card buff (`BuffFlag.PARTNER`: no duration, removed on turning back).
#[test]
fn a_partner_cards_owner_buff_lasts_while_it_stays_transformed() {
    let (mut sim, session, _) = carded(None, Role::GameMaster);
    transform(&mut sim, session);
    assert_eq!(owner_cards(&sim), [(21, true)]);
    sim.advance(6_000).unwrap();
    assert_eq!(owner_cards(&sim), [(21, true)], "past the card's 5 s");
    send(&mut sim, session, &["psl 0"]);
    assert!(owner_cards(&sim).is_empty(), "turned back");
}

/// `eqinfo 7` of the card a partner wears answers its partner card window (`pslinfo`): the card's element, rate, level,
/// speed and resistances, its learned skills by slot with their ranks; not a player card's `slinfo`.
///
/// Source: reference server, `eqinfo` of a partner card (the partner specialist information packet).
#[test]
fn eqinfo_of_a_worn_partner_card_answers_pslinfo() {
    let (mut sim, session, _) = carded(Some(learned([None, Some((311, 7)), None])), Role::GameMaster);
    let lines = send(&mut sim, session, &["eqinfo 7 1 12"]);
    assert!(with(&lines, "slinfo").is_empty(), "{lines:?}");
    assert_eq!(
        with(&lines, "pslinfo"),
        ["pslinfo 1055 2 20 1 2 0 7 0 0 0.0 311.7 0.0 0 0 0 0 0 0 0 0 0"],
        "{lines:?}"
    );
}

/// A reload that changes a transformed partner's speed (its card's `speed` 2 → 4) sends its `cond 2` with the new
/// speed, as a change of its gear does.
///
/// Source: reference server, the mate's `cond` after its statistics change (its speed).
#[test]
fn a_reload_that_changes_a_partners_speed_sends_its_cond() {
    let (mut sim, session, id) = carded(None, Role::GameMaster);
    transform(&mut sim, session);
    assert!(transformed(&sim));
    sim.received(session).unwrap();
    let speed = |sim: &Simulator| {
        let key = record(sim, 0, 1, CompanionRef::partner(0)).unwrap().mate().unwrap();
        world(sim, 0).mate_sheet(key).unwrap().vitals().speed
    };
    let before = speed(&sim);
    crate::support::reload(
        &mut sim,
        "items/01.toml",
        &[(
            "specialist = { partner = true, morph = 5, speed = 2,",
            "specialist = { partner = true, morph = 5, speed = 4,",
        )],
    );
    assert_eq!(speed(&sim), before + 2);
    let lines = sim.received(session).unwrap();
    assert_eq!(
        with(&lines, &format!("cond 2 {id} ")),
        [format!("cond 2 {id} 0 0 {}", before + 2)],
        "{lines:?}"
    );
}

/// A partner card added by a reload (1056, the skills of 1055), before the item 1080 it replaces the header of.
const ANOTHER_CARD: &str = "[[item]]
id = 1056
name = 8
pocket = \"specialist\"
kind = \"specialist\"
sub_kind = 4
slot = \"specialist\"
level = 1
specialist = { partner = true, morph = 5 }
morph = 7

[[item]]
id = 1080
";

/// A reload that makes the card a transformed partner wears no partner card any more turns the partner back (its
/// owner buff ends, `dpski 0`) and its card's skills are refused.
///
/// Source: reference server, the partner card taken off (the partner turned back); the `u_ps` handler (a skill only
/// from the card it wears).
#[test]
fn a_reload_that_unmakes_a_worn_partner_card_turns_the_partner_back() {
    let (mut sim, session, id) = carded(Some(learned([Some((310, 4)), None, None])), Role::GameMaster);
    transform(&mut sim, session);
    assert!(transformed(&sim));
    assert_eq!(owner_cards(&sim), [(21, true)]);
    sim.received(session).unwrap();
    crate::support::reload(
        &mut sim,
        "items/01.toml",
        &[
            (
                "specialist = { partner = true, morph = 5,",
                "specialist = { partner = false, morph = 5,",
            ),
            // Another partner card keeps the card skills' upgrade type defined.
            ("[[item]]\nid = 1080\n", ANOTHER_CARD),
        ],
    );
    assert!(!transformed(&sim));
    assert!(owner_cards(&sim).is_empty());
    let lines = sim.received(session).unwrap();
    assert!(lines.iter().any(|line| line == "dpski 0"), "{lines:?}");
    let ready = record(&sim, 0, 1, CompanionRef::partner(0))
        .unwrap()
        .live
        .skill_ready_at;
    let (monster, _) = still_monster(&mut sim, 1);
    send(&mut sim, session, &[&format!("u_ps {id} 3 {monster} 0 0 0")]);
    assert_eq!(
        record(&sim, 0, 1, CompanionRef::partner(0))
            .unwrap()
            .live
            .skill_ready_at,
        ready
    );
}
