//! The server data of format 4 (`docs/spec/content/format.md` §2–§3, `docs/plan/phase-6.md` D125): the specialist and
//! companion tables on the synthetic content, their accessors at the boundaries, the new fields of items, skills and
//! cards, the validation rules, the whole-content references, the diff of each new part.

use crate::support::{problems, synthetic};
use content::reload::{ContentKind, ContentPart};
use content::{ChangeSet, Content, Decimal, Element, Member, PointKind, Reason, Tier, XpTable};
use ids::{CardId, ItemVnum, MonsterVnum, SkillVnum};

content::declare_reads!(
    /// The two new parts.
    struct Reads {
        SpecialistRules: ReadAtUse,
        CompanionRules: ReadAtUse,
    }
);

fn edited(content: &Content, path: &str, from: &str, to: &str) -> Result<content::Prepared, content::Refused> {
    let text = String::from_utf8(content.source().file(path).unwrap().to_vec()).unwrap();
    assert!(text.contains(from), "{path} holds {from:?}");
    let mut changes = ChangeSet::new();
    changes.write(path, text.replacen(from, to, 1).into_bytes());
    content::prepare(content, changes)
}

fn refused(
    content: &Content,
    path: &str,
    from: &str,
    to: &str,
) -> Vec<(String, Option<usize>, Option<&'static str>, Reason)> {
    match edited(content, path, from, to) {
        Ok(_) => panic!("{path}: {from:?} -> {to:?} is accepted"),
        Err(refused) => problems(&refused),
    }
}

fn range(value: i64, least: i64, most: i64) -> Reason {
    Reason::OutOfRange { value, least, most }
}

#[test]
fn the_specialist_tables_answer_at_their_boundaries() {
    let content = synthetic();
    let view = content.view::<Reads>();
    let specialists = view.specialists();
    assert!(specialists.is_present());
    assert_eq!(specialists.transform().cooldown_ms, 10_000);
    assert!(specialists.stops_drain(CardId::new(21)));
    assert!(!specialists.stops_drain(CardId::new(1)));
    // Free points: max(0, level − 2) × 3 + by upgrade.
    assert_eq!(specialists.free_points(1, 0), 0);
    assert_eq!(specialists.free_points(2, 0), 0);
    assert_eq!(specialists.free_points(3, 0), 3);
    assert_eq!(specialists.free_points(10, 15), 24 + 30);
    assert_eq!(specialists.free_points(10, 20), 24 + 45);
    // Past the table: no upgrade bonus.
    assert_eq!(specialists.free_points(10, 21), 24);
    // The cap: 20 to +15, one more per upgrade to +19, the last band past it (D139).
    let caps: Vec<u8> = [0, 15, 16, 19, 20]
        .into_iter()
        .map(|upgrade| specialists.level_cap(upgrade))
        .collect();
    assert_eq!(caps, [20, 20, 21, 24, 24]);
    // Attack costs: 1 per level to 5, 2 to 15, 3 to 57; past the table, the last row's level.
    let levels: Vec<u32> = [0, 5, 6, 7, 15, 17, 18, 45, 60]
        .into_iter()
        .map(|points| specialists.level_of(PointKind::Attack, points))
        .collect();
    assert_eq!(levels, [0, 5, 5, 6, 10, 10, 11, 20, 24]);
    // Attack effect: 4 per level to 10, then 40 + 6 per level to 20, then 100 + 10 per level (the rows above the
    // cap of +15).
    let values: Vec<i64> = [0, 1, 10, 11, 20, 22, 30]
        .into_iter()
        .map(|level| specialists.effect_of(PointKind::Attack, level))
        .collect();
    assert_eq!(values, [0, 4, 40, 46, 100, 120, 140]);
    assert_eq!(specialists.bonuses(PointKind::Defence).len(), 2);
    // Experience: by table, none at the highest level.
    assert_eq!(specialists.level_xp(XpTable::Normal, 1), Some(100));
    assert_eq!(specialists.level_xp(XpTable::Fun, 9), Some(100));
    assert_eq!(specialists.level_xp(XpTable::SideJob, 9), Some(950));
    assert_eq!(specialists.level_xp(XpTable::Normal, 10), None);
    assert_eq!(specialists.level_xp(XpTable::Normal, 0), None);
    let times: Vec<u8> = (1..=6).map(|level| specialists.low_level_times(level)).collect();
    assert_eq!(times, [10, 10, 5, 5, 1, 1]);
    assert_eq!(specialists.character_job_percent(4), 0);
    assert_eq!(specialists.character_job_percent(5), 50);
    assert_eq!(
        specialists.wings(2).collect::<Vec<_>>(),
        [CardId::new(4), CardId::new(21)]
    );
    assert_eq!(specialists.wings(0).len(), 0);
    assert_eq!(specialists.wings(3).len(), 0);
}

#[test]
fn a_tier_counts_from_its_written_start() {
    // The reference's defence effect rows: the row up to 115 counts from 110, below the previous row's end.
    let rows = [
        Tier {
            up_to: 100,
            from: 90,
            base: 450,
            step: 10,
        },
        Tier {
            up_to: 115,
            from: 110,
            base: 660,
            step: 14,
        },
    ];
    assert_eq!(Tier::value(&rows, 100), 550);
    assert_eq!(Tier::value(&rows, 101), 534);
    assert_eq!(Tier::value(&rows, 110), 660);
    assert_eq!(Tier::value(&[], 10), 0);
    assert_eq!(Tier::level(&[], 10), 0);
}

#[test]
fn the_companion_tables_answer_at_their_boundaries() {
    let content = synthetic();
    let view = content.view::<Reads>();
    let companions = view.companions();
    assert!(companions.is_present());
    assert_eq!(companions.limits().max_level, 10);
    // Pets × 0.05, partners × 0.2, rounded down; none at the highest level.
    assert_eq!(companions.level_xp(1, false), Some(5));
    assert_eq!(companions.level_xp(2, false), Some(12));
    assert_eq!(companions.level_xp(2, true), Some(50));
    assert_eq!(companions.level_xp(10, true), None);
    assert_eq!(
        companions.owner_multiplier(Member::None, Member::None),
        Decimal::from_ten_thousandths(10_000)
    );
    assert_eq!(
        companions.owner_multiplier(Member::Alive, Member::Dead),
        Decimal::from_ten_thousandths(9_000)
    );
    assert_eq!(
        companions.owner_multiplier(Member::Dead, Member::Alive),
        Decimal::from_ten_thousandths(10_000)
    );
    assert_eq!(companions.share(false, true), Decimal::from_ten_thousandths(625));
    assert_eq!(companions.share(true, false).times(1_000), 200);
    assert_eq!(
        companions.instant_savers(true).collect::<Vec<_>>(),
        [ItemVnum::new(1082)]
    );
    assert!(companions.is_partner_weapon(ItemVnum::new(1080)));
    assert!(!companions.is_partner_weapon(ItemVnum::new(1081)));
    assert!(companions.is_partner_armour(ItemVnum::new(1081)));
    // Agility: +2 while the owner is below the monster's level + 5, +1 below + 10.
    assert_eq!(companions.agility_gain(7, 3), 2);
    assert_eq!(companions.agility_gain(8, 3), 1);
    assert_eq!(companions.agility_gain(13, 3), 0);
    assert_eq!(
        companions.rank(7).map(|rank| rank.scale.ten_thousandths()),
        Some(25_000)
    );
    assert!(companions.rank(8).is_none());
    // The owner's buff, by the card's look (7): the card + the average rank (at least 1) − 1.
    assert_eq!(companions.partner_owner_buff(7, 0), Some(CardId::new(21)));
    assert_eq!(companions.partner_owner_buff(7, 21), Some(CardId::new(27)));
    assert_eq!(companions.partner_owner_buff(5, 21), None);
    assert_eq!(
        companions.pet_buffs(MonsterVnum::new(40)).collect::<Vec<_>>(),
        [CardId::new(21)]
    );
    assert!(companions.race(3).is_some_and(|race| race.hp.c == 200));
    assert!(companions.race(4).is_none());
}

#[test]
fn decimals_read_four_places_exactly() {
    let content = synthetic();
    let path = "companions.toml";
    let next = edited(&content, path, "pet_factor = 0.05", "pet_factor = 0.0499").unwrap();
    assert_eq!(
        next.content().companions().experience().pet_factor,
        Decimal::from_ten_thousandths(499)
    );
    assert_eq!(Decimal::from_ten_thousandths(10_450).to_string(), "1.045");
    assert_eq!(Decimal::from_ten_thousandths(20_000).to_string(), "2");
    let problems = refused(&content, path, "pet_factor = 0.05", "pet_factor = 0.05001");
    assert!(
        matches!(&problems[..], [(_, _, _, Reason::Syntax(text))] if text.contains("four decimal places")),
        "{problems:?}"
    );
}

#[test]
fn the_new_fields_of_items_skills_and_cards_load() {
    let content = synthetic();
    let fire = content.item(ItemVnum::new(1051)).unwrap().stats().specialist.unwrap();
    assert_eq!(fire.element, Element::Fire);
    assert_eq!(fire.xp_table, XpTable::Normal);
    assert!(fire.accepts_fairy(Element::Fire));
    assert!(!fire.accepts_fairy(Element::Water));
    let neutral = content.item(ItemVnum::new(50)).unwrap().stats().specialist.unwrap();
    assert!(neutral.accepts_fairy(Element::Shadow));
    let renegade = content::Specialist {
        element: Element::Shadow,
        fairy_elements: content::Elements::EMPTY.with(Element::Light).with(Element::Shadow),
        ..content::Specialist::default()
    };
    assert!(renegade.accepts_fairy(Element::Light));
    assert!(!renegade.accepts_fairy(Element::Fire));
    assert_eq!(content.skill(SkillVnum::new(301)).unwrap().specialist_level, 4);
    assert_eq!(content.skill(SkillVnum::new(300)).unwrap().specialist_level, 0);
    let path = "items/01.toml";
    let next = edited(
        &content,
        path,
        "specialist = { morph = 3, points = 4, speed = 1, element = \"fire\" }",
        "specialist = { morph = 3, points = 4, speed = 1, element = \"fire\", xp_table = \"fun\", fairy_elements = [\"light\", \"fire\"] }",
    )
    .unwrap();
    let card = next
        .content()
        .item(ItemVnum::new(1051))
        .unwrap()
        .stats()
        .specialist
        .unwrap();
    assert_eq!(card.xp_table, XpTable::Fun);
    assert_eq!(
        card.fairy_elements.iter().collect::<Vec<_>>(),
        [Element::Fire, Element::Light]
    );
    assert_eq!(next.diff().parts().collect::<Vec<_>>(), [ContentPart::ItemStats]);
    let next = edited(
        &content,
        "cards/00.toml",
        "[[card]]\nid = 1\n",
        "[[card]]\nid = 1\nkept_on_specialist_change = true\n",
    )
    .unwrap();
    assert_eq!(next.diff().parts().collect::<Vec<_>>(), [ContentPart::Cards]);
    // A saved card survives a specialist change, as it survives a death.
    assert!(content.card(CardId::new(6)).unwrap().kept_on_specialist_change);
    assert!(!content.card(CardId::new(1)).unwrap().kept_on_specialist_change);
}

#[test]
fn specialists_are_in_range() {
    let content = synthetic();
    let path = "specialists.toml";
    let at = |field, reason| (path.to_owned(), None, Some(field), reason);
    assert_eq!(
        refused(&content, path, "bar_ms = 2000", "bar_ms = 0"),
        [at("transform.bar_ms", range(0, 1, 600_000))]
    );
    assert_eq!(
        refused(&content, path, "max_normal = 1000", "max_normal = 0"),
        [at("points.max_normal", range(0, 1, i64::from(u32::MAX)))]
    );
    assert_eq!(
        refused(&content, path, "by_upgrade = [0, 2, 4, 6, 8, 10,", "by_upgrade = ["),
        [at("free_points.by_upgrade", range(15, 16, 21))]
    );
    assert_eq!(
        refused(&content, path, "by_upgrade = [0, 2, 4,", "by_upgrade = [0, 4, 2,"),
        [at("free_points.by_upgrade", range(0, 1, 0))]
    );
    assert_eq!(
        refused(
            &content,
            path,
            "{ up_to = 15, from = 5, base = 5, step = 2 }",
            "{ up_to = 15, from = 5, base = 5, step = 0 }"
        ),
        [at("costs.attack", Reason::Zero)]
    );
    assert_eq!(
        refused(
            &content,
            path,
            "{ up_to = 15, from = 5, base = 5, step = 2 }",
            "{ up_to = 5, from = 5, base = 5, step = 2 }"
        ),
        [at("costs.attack", range(5, 6, 65_535))]
    );
    assert_eq!(
        refused(
            &content,
            path,
            "{ up_to = 25, from = 5, base = 5, step = 2 }",
            "{ up_to = 25, from = 30, base = 5, step = 2 }"
        ),
        [at("costs.defence", range(30, 0, 25))]
    );
    assert_eq!(
        refused(
            &content,
            path,
            "attack = [{ up_to = 10, step = 4 }",
            "attack = [{ up_to = 10, base = 50, step = 4 }"
        ),
        [at("effects.attack", range(40, 50, i64::from(u32::MAX)))]
    );
    assert_eq!(
        refused(
            &content,
            path,
            "{ level = 10, defence = 4 }",
            "{ level = 5, defence = 4 }"
        ),
        [at("bonuses.hp_mp", range(5, 6, 255))]
    );
    assert_eq!(
        refused(&content, path, "max_level = 10", "max_level = 11"),
        [
            at("experience.normal", range(9, 10, 99)),
            at("experience.fun", range(9, 10, 99)),
            at("experience.side_job", range(9, 10, 99))
        ]
    );
    assert_eq!(
        refused(
            &content,
            path,
            "character_job_percent = 50",
            "character_job_percent = 101"
        ),
        [at("experience.character_job_percent", range(101, 0, 100))]
    );
    assert_eq!(
        refused(&content, path, "design = 2\n", "design = 1\n"),
        [at(
            "wings.design",
            Reason::Duplicate {
                kind: ContentKind::Specialists,
                id: 1
            }
        )]
    );
    // A wings card the content lacks.
    assert_eq!(
        refused(&content, path, "cards = [4, 21]", "cards = [4, 99]"),
        [at(
            "wings.cards",
            Reason::Unknown {
                kind: ContentKind::Card,
                id: 99
            }
        )]
    );
}

#[test]
fn companions_are_in_range() {
    let content = synthetic();
    let path = "companions.toml";
    let at = |field, reason| (path.to_owned(), None, Some(field), reason);
    assert_eq!(
        refused(&content, path, "max_level = 10", "max_level = 111"),
        [
            at("limits.max_level", range(111, 2, 110)),
            at("experience.level", range(9, 110, 255))
        ]
    );
    assert_eq!(
        refused(&content, path, "pet_alive = 1.04", "pet_alive = 2.5"),
        [at("experience.owner.pet_alive", range(25_000, 0, 20_000))]
    );
    assert_eq!(
        refused(
            &content,
            path,
            "{ rank = 7, chance = 2, scale = 2.5 }",
            "{ rank = 6, chance = 2, scale = 2.5 }"
        ),
        [
            at(
                "partner_cards.ranks",
                Reason::Duplicate {
                    kind: ContentKind::Companions,
                    id: 6
                }
            ),
            at("partner_cards.ranks", Reason::Missing)
        ]
    );
    assert_eq!(
        refused(
            &content,
            path,
            "{ rank = 7, chance = 2, scale = 2.5 }",
            "{ rank = 8, chance = 2, scale = 2.5 }"
        ),
        [
            at("partner_cards.ranks", range(8, 1, 7)),
            at("partner_cards.ranks", Reason::Missing)
        ]
    );
    assert_eq!(
        refused(
            &content,
            path,
            "{ rank = 1, chance = 10, scale = 0.3 }",
            "{ rank = 1, chance = 0, scale = 0.3 }"
        ),
        [at("partner_cards.ranks", Reason::Zero)]
    );
    assert_eq!(
        refused(&content, path, "instant_percent = 100", "instant_percent = 0"),
        [at("revival.instant_percent", range(0, 1, 100))]
    );
    assert_eq!(
        refused(&content, path, "{ within = 10, gain = 1 }", "{ within = 5, gain = 1 }"),
        [at("partner_cards.agility", range(5, 6, 255))]
    );
    // What the tables name exists.
    assert_eq!(
        refused(&content, path, "delayed_saver = 1083", "delayed_saver = 1099"),
        [at(
            "revival.delayed_saver",
            Reason::Unknown {
                kind: ContentKind::Item,
                id: 1099
            }
        )]
    );
    assert_eq!(
        refused(&content, path, "pet = 40", "pet = 42"),
        [at(
            "pet_buffs.pet",
            Reason::Unknown {
                kind: ContentKind::Monster,
                id: 42
            }
        )]
    );
}

#[test]
fn a_specialist_skill_names_a_card() {
    let content = synthetic();
    let path = "skills/00.toml";
    let problems = refused(
        &content,
        path,
        "upgrade_type = 1\nspecialist_level = 4",
        "upgrade_type = 9\nspecialist_level = 4",
    );
    assert_eq!(problems.len(), 1);
    assert_eq!(
        (problems[0].0.as_str(), problems[0].2, &problems[0].3),
        (path, Some("upgrade_type"), &Reason::NoCard { morph: 9 })
    );
    let problems = refused(
        &content,
        path,
        "cast_id = 2\nrange = 1\ncooldown = 60\nupgrade_type = 5",
        "cast_id = 2\nrange = 1\ncooldown = 60\nupgrade_type = 7",
    );
    assert_eq!(problems[0].3, Reason::NoCard { morph: 7 });
}

#[test]
fn each_new_part_has_its_diff() {
    let content = synthetic();
    let next = edited(
        &content,
        "specialists.toml",
        "cooldown_ms = 10000",
        "cooldown_ms = 30000",
    )
    .unwrap();
    assert_eq!(next.diff().parts().collect::<Vec<_>>(), [ContentPart::SpecialistRules]);
    assert_eq!(next.diff().to_string(), "specialists: changed");
    let next = edited(&content, "companions.toml", "kennel_hp = 1", "kennel_hp = 2").unwrap();
    assert_eq!(next.diff().parts().collect::<Vec<_>>(), [ContentPart::CompanionRules]);
    assert_eq!(next.diff().to_string(), "companions: changed");
    let comment = edited(&content, "companions.toml", "[limits]", "# limits\n[limits]").unwrap();
    assert!(comment.diff().is_empty());
    assert!(comment.content().shares_table_with(&content, ContentKind::Companions));
    // Without the files, the tables are empty.
    let mut changes = ChangeSet::new();
    changes.remove("specialists.toml");
    changes.remove("companions.toml");
    let bare = content::prepare(&content, changes).unwrap();
    assert!(!bare.content().specialists().is_present());
    assert!(!bare.content().companions().is_present());
    assert_eq!(bare.content().specialists().free_points(30, 5), 0);
}

/// The client's own data has specialist skills of no card: read from scratch they are gaps, listed by the status
/// text; a change that keeps them is taken, one that makes a new one is refused (`format.md` §3, question 22).
#[test]
fn a_skill_of_no_card_from_the_client_is_a_gap() {
    let content = synthetic();
    let scratch = crate::support::Scratch::new("cardless-skill");
    crate::data::copy_folder(&crate::support::synthetic_root(), scratch.root());
    let skills = String::from_utf8(content.source().file("skills/00.toml").unwrap().to_vec()).unwrap();
    let skills = skills.replacen(
        "upgrade_type = 1\nspecialist_level = 4",
        "upgrade_type = 9\nspecialist_level = 4",
        1,
    );
    scratch.write("skills/00.toml", &skills);
    let loaded = content::load(scratch.root()).unwrap();
    assert_eq!(*loaded.gaps().cardless_skills, [SkillVnum::new(301)]);
    assert!(
        content::status::GapsText(&loaded)
            .to_string()
            .ends_with("specialist skills of no card: 1 301")
    );
    let kept = edited(&loaded, "specialists.toml", "cooldown_ms = 10000", "cooldown_ms = 9000").unwrap();
    assert_eq!(*kept.content().gaps().cardless_skills, [SkillVnum::new(301)]);
    let problems = refused(
        &loaded,
        "skills/00.toml",
        "cooldown = 60\nupgrade_type = 5",
        "cooldown = 60\nupgrade_type = 8",
    );
    assert_eq!(problems[0].3, Reason::NoCard { morph: 8 });
}
