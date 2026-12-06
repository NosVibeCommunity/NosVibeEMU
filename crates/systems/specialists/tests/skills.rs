//! The skill list and the skills a player can use, untransformed and transformed, for a character knowing many passive
//! skills and wearing a tattoo (the owner's play test 6, 2026-12-06: `docs/spec/specialists/skills.md` §2).

use crate::support::{CARD, TOWN, enter, hero, player, send, transform, with};
use content::Content;
use game_api::items::Tattoo;
use ids::SkillVnum;
use std::sync::{Arc, OnceLock};
use testkit::sim::{SimConfig, Simulator};

/// The active tattoo skill: cast ID 40, a buff of card 2 on its user (invented numbers).
const TATTOO: u16 = 720;
/// The tattoo's level: its buff lands as card 2 + 2 = 4.
const TATTOO_LEVEL: u8 = 2;
/// The passive skills added: 140 of them, numbered below the class's skills (50 to 189), as a game master's
/// character can know every passive skill of the game (the full content has 132).
const PASSIVES: std::ops::Range<u16> = 50..190;

/// The specialists' test content, plus [`PASSIVES`] and the [`TATTOO`] skill.
fn content() -> Arc<Content> {
    static CONTENT: OnceLock<Arc<Content>> = OnceLock::new();
    let content = CONTENT.get_or_init(|| {
        let base = crate::support::content();
        let skills = base.source().file("skills/00.toml").expect("the skill file");
        let mut text = String::from(std::str::from_utf8(skills).expect("text"));
        for id in PASSIVES {
            text.push_str(&format!(
                "\n[[skill]]\nid = {id}\nname = 1\nkind = \"passive\"\ncast_id = 0\nclass = 0\n"
            ));
        }
        text.push_str(&format!(
            "\n[[skill]]\nid = {TATTOO}\nname = 1\nkind = \"player\"\ncast_id = 40\nclass = 27\ntarget = \"self\"\n\
             affects = \"buff_for_allies\"\ncooldown = 10\neffects = [{{ bcard = \"25.1\", first = 100, second = 2, \
             cast = 0 }}]\n"
        ));
        let mut changes = content::ChangeSet::new();
        changes.write("skills/00.toml", text.into_bytes());
        Arc::new(
            content::prepare(&base, changes)
                .expect("the test skills load")
                .into_content(),
        )
    });
    Arc::clone(content)
}

/// The learned passive skills as `ski` ends with them: [`PASSIVES`], then the synthetic passive skill 204.
fn passives() -> String {
    PASSIVES.chain([204]).map(|id| format!(" {id}")).collect()
}

/// Hero 1 wearing the test card, knowing 200 to 204 (204 a passive skill) and every [`PASSIVES`], with the [`TATTOO`] at its level.
fn many_skills(sim: &mut Simulator) -> testkit::sim::SessionId {
    let mut record = hero(1, Some(CARD), None, TOWN, (5, 5));
    let mut skills: Vec<SkillVnum> = PASSIVES.chain(200..=204).map(SkillVnum::new).collect();
    skills.sort_unstable();
    record.progress.skills = skills;
    record.items.tattoos[0] = Some(Tattoo {
        skill: SkillVnum::new(TATTOO),
        level: TATTOO_LEVEL,
    });
    let (session, lines) = enter(sim, record);
    assert_eq!(
        with(&lines, "ski "),
        [format!(
            "ski 0 220 221 {TATTOO}|{TATTOO_LEVEL} 200 201 202 203{}",
            passives()
        )],
        "the active skills are listed, then every passive one"
    );
    session
}

/// A character knowing more skills than the former cap of 128 (here 145 and a tattoo) gets them all in `ski`: the
/// active ones first, untransformed its own, transformed its card's (990, 993, 994, 995 by cast ID), then the passive
/// ones by number. Before the fix the passive skills, numbered below the others, filled the list: the card's skills
/// (and untransformed its own active ones) were left out, and the client drew an empty skill window.
///
/// Source: reference server, the skill list generator (no cap); the owner's play test 6 (a game master knowing 129
/// passive skills transformed with an empty skill window).
#[test]
fn every_skill_is_listed_for_a_character_knowing_many_passive_ones() {
    let mut sim = Simulator::with_game(content(), SimConfig::default()).expect("the game registers");
    let one = many_skills(&mut sim);
    let lines = transform(&mut sim, one);
    assert_eq!(
        with(&lines, "ski "),
        [format!(
            "ski 0 990 990 {TATTOO}|{TATTOO_LEVEL} 990 993 994 995{}",
            passives()
        )],
    );
    // The card's skill of cast ID 3 is usable.
    let used = send(&mut sim, one, &["u_s 3 1 1"]);
    assert!(with(&used, "cancel").is_empty(), "{used:?}");
}

/// A tattoo's skill is usable through `u_s` with its cast ID, untransformed and transformed; its buff lands at the
/// tattoo's level (card 2 + 2 = card 4).
///
/// Source: reference server, the skill handler (the tattoos' skills after the character's or the card's) and the
/// "causes a card" BCard (the card plus the caster's tattoo level of the skill); the owner's play test 6
/// (`u_s 40 1 3` refused with `cancel`, transformed and not).
#[test]
fn a_tattoo_skill_is_used_untransformed_and_transformed() {
    let mut sim = Simulator::with_game(content(), SimConfig::default()).expect("the game registers");
    let one = many_skills(&mut sim);
    let lines = send(&mut sim, one, &["u_s 40 1 1"]);
    assert!(with(&lines, "cancel").is_empty(), "{lines:?}");
    assert_eq!(with(&lines, "su ").len(), 1, "{lines:?}");
    let buffs = with(&lines, "bf ");
    assert!(buffs.iter().any(|line| line.starts_with("bf 1 1 0.4.")), "{lines:?}");
    assert!(player(&sim, 1).specialist.is_none());

    // The bar waits 2 s after a skill, transforming for every cooldown to end (the tattoo's: 1 s).
    sim.advance(3_000).unwrap();
    sim.received(one).unwrap();
    let lines = transform(&mut sim, one);
    assert!(player(&sim, 1).specialist.is_some(), "transformed: {lines:?}");
    let lines = send(&mut sim, one, &["u_s 40 1 1"]);
    assert!(with(&lines, "cancel").is_empty(), "{lines:?}");
    assert_eq!(with(&lines, "su ").len(), 1, "{lines:?}");
}
