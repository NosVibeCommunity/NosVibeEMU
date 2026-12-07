//! The social and economy rules of format 6 (`docs/spec/content/format.md` §2–§3, `docs/plan/phase-8.md` D168):
//! `social.toml`, `families.toml`, `bazaar.toml`, `progression.toml` `[groups]`, `world.toml` `[[chat_links]]` and an
//! item's `family_upgrade` on the synthetic content, their accessors, the validation rules, the whole-content
//! references, the absent files' official values and the diff of each new part.

use crate::support::{problems, synthetic};
use content::reload::{ContentKind, ContentPart};
use content::{
    BazaarKeys, BazaarRules, ChangeSet, ChatScope, Content, FamilyUpgradeKind, ItemFacts, MedalTier, Reason, level_band,
};
use ids::{ItemVnum, MapId};

content::declare_reads!(
    /// The three new parts and the parts holding the new tables.
    struct Reads {
        SocialRules: ReadAtUse,
        FamilyRules: ReadAtUse,
        BazaarRules: ReadAtUse,
        Progression: ReadAtUse,
        WorldSettings: ReadAtUse,
        ItemAttributes: ReadAtUse,
    }
);

fn edited(content: &Content, path: &str, from: &str, to: &str) -> Result<content::Prepared, content::Refused> {
    let text = String::from_utf8(content.source().file(path).unwrap().to_vec()).unwrap();
    assert!(text.contains(from), "{path} holds {from:?}");
    let mut changes = ChangeSet::new();
    changes.write(path, text.replacen(from, to, 1).into_bytes());
    content::prepare(content, changes)
}

/// The problems of a refused edit: (file, field, reason).
fn refused(content: &Content, path: &str, from: &str, to: &str) -> Vec<(String, Option<&'static str>, Reason)> {
    match edited(content, path, from, to) {
        Ok(_) => panic!("{path}: {from:?} -> {to:?} is accepted"),
        Err(refused) => problems(&refused)
            .into_iter()
            .map(|(file, _, field, reason)| (file, field, reason))
            .collect(),
    }
}

#[test]
fn the_social_rules_are_read_as_written() {
    let content = synthetic();
    let view = content.view::<Reads>();
    let social = view.social_rules();
    assert!(social.is_present());
    assert_eq!(social.chat().say_max_chars, 60);
    assert_eq!(social.chat().speaker_max_chars, 120);
    assert_eq!(social.chat().speaker_scope, ChatScope::Realm);
    // The limited speaker is spent first: the file's order.
    assert_eq!(
        social.speaker_items().collect::<Vec<_>>(),
        [ItemVnum::new(1270), ItemVnum::new(1271)]
    );
    assert_eq!(social.group().max_members, 3);
    assert_eq!(social.friends().max_blacklist, 50);
    assert!(social.notes().block_blacklisted);
}

/// The family upgrades are the client's items (`family_upgrade`) and `families.toml`'s values.
#[test]
fn the_family_rules_and_upgrade_items_are_read_as_written() {
    let content = synthetic();
    let view = content.view::<Reads>();
    let families = view.family_rules();
    assert_eq!(families.create().fee, 1000);
    assert_eq!(families.max_level(), 5);
    assert_eq!(families.level_of(250), 3);
    assert_eq!(families.level_up_award(4), Some(80));
    assert_eq!(families.level_up_award(3), None);
    assert_eq!(families.upgrade_value(FamilyUpgradeKind::Warehouse, 2), Some(6));
    assert_eq!(families.faction_eggs().count(), 2);
    let second = view
        .item_attributes(ItemVnum::new(1281))
        .unwrap()
        .family_upgrade
        .unwrap();
    assert_eq!(
        (second.min_family_level, second.requires(), second.kind, second.level),
        (3, Some(ItemVnum::new(1280)), FamilyUpgradeKind::AttackDefence, 2)
    );
    assert!(view.item_attributes(ItemVnum::new(1)).unwrap().family_upgrade.is_none());
}

#[test]
fn the_bazaar_rules_are_read_as_written() {
    let content = synthetic();
    let bazaar = content.view::<Reads>().bazaar_rules();
    assert_eq!(bazaar.doc().page_size, 2);
    assert_eq!(bazaar.tier(false).max_listings, 3);
    assert_eq!(bazaar.tier(true).max_unit_price, None);
    assert_eq!(bazaar.duration_days(true, 2), Some(7));
    assert_eq!(bazaar.duration_days(false, 2), None);
    assert_eq!(bazaar.listing_fee(false, 1_234_567, 1), 6_172);
    assert_eq!(bazaar.listing_fee(true, 1_002_000, 7), 3_507);
    let medal = bazaar.medal(ItemVnum::new(1272)).unwrap();
    assert_eq!((medal.days, medal.tier), (7, MedalTier::Gold));
    assert_eq!(bazaar.category(5).unwrap().sub[1].name, "crusader");
    assert!(bazaar.category(2).is_none());
    assert_eq!(bazaar.doc().expired_storage_days, None);
}

/// The search keys of a listed item (D167; the reference's categorisation and filter bands): a weapon of two classes
/// has no class subcategory; a card is searched by its own level and its perfection, under its morph's subcategory
/// (named in the tree); a jewel by its definition's level; a rarity of −2 has no band.
#[test]
fn an_items_search_keys_come_from_its_definition_and_values() {
    let content = synthetic();
    let view = content.view::<Reads>();
    let keys = |rules: &BazaarRules, vnum: u32, facts: ItemFacts| {
        let vnum = ItemVnum::new(vnum);
        rules.search_keys(
            content.item(vnum).unwrap().stats(),
            view.item_attributes(vnum).unwrap(),
            facts,
        )
    };
    let synthetic_rules = view.bazaar_rules();
    assert_eq!(
        keys(
            synthetic_rules,
            1,
            ItemFacts {
                rarity: 7,
                upgrade: 10,
                ..ItemFacts::default()
            }
        ),
        BazaarKeys {
            category: 1,
            subs: [0, 0],
            level: 1,
            rarity: 8,
            upgrade: 11
        }
    );
    assert_eq!(
        keys(
            synthetic_rules,
            30,
            ItemFacts {
                rarity: -2,
                upgrade: 16,
                ..ItemFacts::default()
            }
        ),
        BazaarKeys {
            category: 4,
            subs: [0, 0],
            level: 1,
            rarity: 0,
            upgrade: 0
        },
        "the synthetic tree has no accessories"
    );
    let card = ItemFacts {
        card_level: 45,
        perfection: 23,
        upgrade: 3,
        ..ItemFacts::default()
    };
    assert_eq!(
        keys(&BazaarRules::default(), 50, card),
        BazaarKeys {
            category: 5,
            subs: [16, 0],
            level: 5,
            rarity: 3,
            upgrade: 4
        },
        "the pyjama card (morph 1) under its official subcategory"
    );
    assert_eq!(
        keys(&BazaarRules::default(), 30, ItemFacts::default()).subs,
        [2, 0],
        "a ring"
    );
    assert_eq!(
        (level_band(0, false), level_band(99, false), level_band(100, false)),
        (0, 10, 0)
    );
    assert_eq!(
        (level_band(1, true), level_band(60, true), level_band(61, true)),
        (12, 17, 11)
    );
}

/// Source: the reference's experience generation (research 1 §2.6): 69/120 and 75/120 for two, 52/120 and 60/120 for
/// three, ÷3 when the owner is outside the group.
#[test]
fn the_group_shares_and_chat_links_are_read_as_written() {
    let content = synthetic();
    let view = content.view::<Reads>();
    let groups = view.progression().groups();
    assert_eq!((groups.denominator, groups.outside_owner_divisor), (120, 3));
    let pair = view.progression().group_share(2).unwrap();
    assert_eq!((pair.level, pair.job), (69, 75));
    assert!(view.progression().group_share(1).is_none());
    assert!(view.progression().group_share(4).is_none());
    let world = view.world();
    assert_eq!(
        world.chat_links(MapId::new(1)).collect::<Vec<_>>(),
        [(MapId::new(5), 30)]
    );
    assert_eq!(
        world.chat_links(MapId::new(5)).collect::<Vec<_>>(),
        [(MapId::new(1), 31)]
    );
    assert_eq!(world.chat_links(MapId::new(2)).count(), 0);
}

/// Without the three files the rules are the official values, not present (format 6 keeps them optional).
#[test]
fn absent_rule_files_are_the_official_values() {
    let content = synthetic();
    let mut changes = ChangeSet::new();
    for path in ["social.toml", "families.toml", "bazaar.toml"] {
        changes.remove(path);
    }
    let bare = content::prepare(&content, changes).unwrap();
    assert_eq!(
        bare.diff().parts().collect::<Vec<_>>(),
        [
            ContentPart::SocialRules,
            ContentPart::FamilyRules,
            ContentPart::BazaarRules
        ]
    );
    let bare = bare.content();
    assert!(!bare.social_rules().is_present());
    assert_eq!(bare.social_rules().chat().speaker_cooldown_ms, 20_000);
    assert_eq!(
        bare.social_rules().speaker_items().collect::<Vec<_>>(),
        [ItemVnum::new(10_028), ItemVnum::new(2_173)]
    );
    assert_eq!(bare.family_rules().create().fee, 200_000);
    assert_eq!(bare.family_rules().level_of(89_550_000), 20);
    assert_eq!(
        bare.family_rules().upgrade_value(FamilyUpgradeKind::Members, 2),
        Some(100)
    );
    assert_eq!(bare.bazaar_rules().tier(true).max_listings, 100);
    assert_eq!(bare.bazaar_rules().medal(ItemVnum::new(5060)).unwrap().days, 30);
}

#[test]
fn the_rule_files_are_checked() {
    let content = synthetic();
    assert_eq!(
        refused(&content, "social.toml", "max_members = 3", "max_members = 4"),
        [(
            "social.toml".to_owned(),
            Some("group.max_members"),
            Reason::OutOfRange {
                value: 4,
                least: 2,
                most: 3
            }
        )]
    );
    assert_eq!(
        refused(&content, "social.toml", "max_inbox = 50", "max_inbox = 0"),
        [("social.toml".to_owned(), Some("notes.max_inbox"), Reason::Zero)]
    );
    // FXP levels rise from 0.
    let found = refused(
        &content,
        "families.toml",
        "[0, 100, 200, 300, 400]",
        "[0, 100, 100, 300, 400]",
    );
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].1, Some("experience.levels"));
    // An upgrade's levels count from 1, each once.
    let found = refused(
        &content,
        "families.toml",
        "level = 2\nvalue = 6",
        "level = 3\nvalue = 6",
    );
    assert_eq!(found[0].1, Some("upgrade"));
    // The fee bounds and the durations of a tier.
    let found = refused(
        &content,
        "bazaar.toml",
        "min = 50, max = 10000",
        "min = 50000, max = 10000",
    );
    assert_eq!(found[0].1, Some("with_medal.listing_fee"));
    let found = refused(
        &content,
        "bazaar.toml",
        "durations = [1, 7, 15, 30]",
        "durations = [7, 1]",
    );
    assert_eq!(found[0].1, Some("with_medal.durations"));
    // A category code once.
    let found = refused(
        &content,
        "bazaar.toml",
        "id = 5\nname = \"specialist\"",
        "id = 1\nname = \"specialist\"",
    );
    assert_eq!(
        found,
        [(
            "bazaar.toml".to_owned(),
            Some("category"),
            Reason::DuplicateName("category 1".into())
        )]
    );
    // A group share above its denominator.
    let found = refused(&content, "progression.toml", "level = 52", "level = 121");
    assert_eq!(found[0].1, Some("groups.share"));
}

/// The whole-content checks: the items the rules name exist, a chat link's maps exist, an upgrade item's prerequisite
/// is its kind's level below, and `families.toml` gives each upgrade item a value.
#[test]
fn the_rules_references_are_checked_against_the_whole_content() {
    let content = synthetic();
    assert_eq!(
        refused(
            &content,
            "social.toml",
            "speaker_items = [1270, 1271]",
            "speaker_items = [1270, 9999]"
        ),
        [(
            "social.toml".to_owned(),
            Some("chat.speaker_items"),
            Reason::Unknown {
                kind: ContentKind::Item,
                id: 9999
            }
        )]
    );
    assert_eq!(
        refused(&content, "bazaar.toml", "item = 1272", "item = 9998"),
        [(
            "bazaar.toml".to_owned(),
            Some("medal.item"),
            Reason::Unknown {
                kind: ContentKind::Item,
                id: 9998
            }
        )]
    );
    let found = refused(&content, "world.toml", "from = 5\nto = 1", "from = 5\nto = 9");
    assert_eq!(
        found,
        [(
            "world.toml".to_owned(),
            Some("chat_links"),
            Reason::UnknownMap(MapId::new(9))
        )]
    );
    let found = refused(&content, "world.toml", "from = 5\nto = 1", "from = 1\nto = 5");
    assert_eq!(found[0].2, Reason::DuplicateName("chat link 1 to 5".into()));
    // Level 2 of attack must follow level 1 of attack, not the warehouse's.
    let found = refused(&content, "items/01.toml", "requires = 1280", "requires = 1282");
    assert_eq!(found[0].1, Some("family_upgrade.requires"));
    // Level 1 needs nothing before it.
    let found = refused(
        &content,
        "items/01.toml",
        "family_upgrade = { min_family_level = 2, kind = \"members\", level = 1 }",
        "family_upgrade = { min_family_level = 2, requires = 1280, kind = \"members\", level = 1 }",
    );
    assert_eq!(found[0].1, Some("family_upgrade.requires"));
    // An upgrade item whose level `families.toml` gives no value.
    let found = refused(
        &content,
        "items/01.toml",
        "kind = \"members\", level = 1",
        "kind = \"potion\", level = 1",
    );
    assert_eq!(found[0].2, Reason::UnknownName("potion level 1".into()));
}

#[test]
fn each_new_part_changes_alone() {
    let content = synthetic();
    let diff = |path: &str, from: &str, to: &str| edited(&content, path, from, to).unwrap().into_parts().1;
    let changed = diff("social.toml", "say_max_chars = 60", "say_max_chars = 61");
    assert!(changed.social_rules());
    assert_eq!(changed.parts().collect::<Vec<_>>(), [ContentPart::SocialRules]);
    assert_eq!(changed.maps(ContentPart::SocialRules), content::Touched::All);
    assert_eq!(changed.to_string(), "social rules: changed");
    let changed = diff("families.toml", "fee = 1000", "fee = 1001");
    assert_eq!(changed.parts().collect::<Vec<_>>(), [ContentPart::FamilyRules]);
    let changed = diff("bazaar.toml", "page_size = 2", "page_size = 3");
    assert_eq!(changed.parts().collect::<Vec<_>>(), [ContentPart::BazaarRules]);
    // The tables in existing files change their file's part.
    let changed = diff(
        "progression.toml",
        "outside_owner_divisor = 3",
        "outside_owner_divisor = 4",
    );
    assert_eq!(changed.parts().collect::<Vec<_>>(), [ContentPart::Progression]);
    let changed = diff("world.toml", "color = 31", "color = 32");
    assert_eq!(changed.parts().collect::<Vec<_>>(), [ContentPart::WorldSettings]);
    let changed = diff("items/01.toml", "min_family_level = 3,", "min_family_level = 4,");
    assert_eq!(changed.parts().collect::<Vec<_>>(), [ContentPart::ItemAttributes]);
}
