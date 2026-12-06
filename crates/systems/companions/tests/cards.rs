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
