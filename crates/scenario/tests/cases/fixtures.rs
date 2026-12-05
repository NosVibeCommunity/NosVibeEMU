//! Fixtures: read from TOML in `fixture.apply`'s form, with its rules (`docs/spec/toolkit/commands.md` §10).

use crate::support::{content, root};
use ids::CharacterId;
use scenario::fixture::{FixtureError, Place, load};

/// The fixtures whose items their scenario lays over the content first (`content.edit`): on the synthetic content
/// alone, their only refusal is the missing item.
const ON_ADDED_ITEMS: [&str; 1] = ["relic"];

#[test]
fn every_fixture_of_the_repository_makes_its_characters() {
    let dir = root().join("scenarios/fixtures");
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_stem().unwrap().to_str().unwrap();
        let fixture = load(&dir, name).unwrap_or_else(|e| panic!("{name}: {e}"));
        fixture.check_account(true).unwrap_or_else(|e| panic!("{name}: {e}"));
        for character in &fixture.characters {
            let made = character.record(CharacterId::new(1), 1, &content());
            if ON_ADDED_ITEMS.contains(&name) {
                assert_eq!(
                    made.err(),
                    Some(FixtureError::Invalid(
                        "an item of a character does not exist in the content"
                    )),
                    "{name}"
                );
            } else {
                made.unwrap_or_else(|e| panic!("{name}: {e}"));
            }
        }
    }
}

#[test]
fn a_fixture_is_named_by_a_plain_word_and_read_strictly() {
    let dir = root().join("scenarios/fixtures");
    assert_eq!(
        load(&dir, "../fixtures/ada"),
        Err(FixtureError::BadName("../fixtures/ada".into()))
    );
    assert_eq!(load(&dir, "Ada"), Err(FixtureError::BadName("Ada".into())));
    assert!(matches!(
        load(&dir, "nobody"),
        Err(FixtureError::Unreadable(_, std::io::ErrorKind::NotFound))
    ));

    let scratch = std::env::temp_dir().join(format!("scenario-fixtures-{}", std::process::id()));
    std::fs::create_dir_all(&scratch).unwrap();
    std::fs::write(scratch.join("typo.toml"), "account = \"a\"\npasword = \"x\"\n").unwrap();
    let typo = load(&scratch, "typo");
    std::fs::remove_dir_all(&scratch).unwrap();
    assert!(
        matches!(&typo, Err(FixtureError::Malformed(_, message)) if message.contains("pasword")),
        "{typo:?}"
    );
}

#[test]
fn the_account_follows_fixture_apply_s_rules() {
    let dir = root().join("scenarios/fixtures");
    let mut fixture = load(&dir, "ada").unwrap();
    assert_eq!(fixture.check_account(true), Ok(testkit::sim::Role::Player));
    fixture.password = None;
    assert_eq!(
        fixture.check_account(true),
        Err(FixtureError::Invalid("a new account needs a password"))
    );
    assert!(
        fixture.check_account(false).is_ok(),
        "an existing account keeps its password"
    );
    fixture.password = Some("with^caret".into());
    assert_eq!(
        fixture.check_account(true),
        Err(FixtureError::Invalid("the password is not one a client can send"))
    );
    fixture.password = Some("secret".into());
    fixture.role = Some("king".into());
    assert!(fixture.check_account(true).is_err());
    fixture.role = Some("gm".into());
    assert_eq!(fixture.check_account(true), Ok(testkit::sim::Role::GameMaster));
    let twice = fixture.characters[0].clone();
    fixture.characters.push(twice);
    assert_eq!(
        fixture.check_account(true),
        Err(FixtureError::Invalid("two characters of the fixture take one slot"))
    );
}

#[test]
fn a_character_is_made_as_fixture_apply_makes_it() {
    let fixture = load(&root().join("scenarios/fixtures"), "bo").unwrap();
    let bo = &fixture.characters[0];
    let record = bo.record(CharacterId::new(7), 1, &content()).unwrap();
    // A martial artist starts with its class's values; saved once, so the world keeps its place.
    assert_eq!(record.class, ids::Class::MartialArtist);
    assert_eq!((record.level, record.hp), (81, 9801));
    assert_eq!((record.map.get(), record.cell.x, record.cell.y), (1, 14, 6));
    assert_eq!(record.save_version, 1);

    let mut wrong = bo.clone();
    wrong.slot = 4;
    assert_eq!(
        wrong.record(CharacterId::new(1), 1, &content()),
        Err(FixtureError::Invalid("a character's slot is out of range"))
    );
    let mut wrong = bo.clone();
    wrong.name = "Bo Bo".into();
    assert!(wrong.record(CharacterId::new(1), 1, &content()).is_err());
    let mut wrong = bo.clone();
    wrong.level = Some(0);
    assert!(wrong.record(CharacterId::new(1), 1, &content()).is_err());
    let mut wrong = bo.clone();
    wrong.map = Some(99);
    assert_eq!(
        wrong.record(CharacterId::new(1), 1, &content()),
        Err(FixtureError::Invalid("a character's map does not exist"))
    );
    // Without a place: the content's start.
    let mut start = bo.clone();
    (start.map, start.x, start.y) = (None, None, None);
    let record = start.record(CharacterId::new(1), 1, &content()).unwrap();
    assert_eq!((record.map.get(), record.cell.x, record.cell.y), (1, 12, 6));
}

#[test]
fn quick_login_s_place_goes_to_the_character_it_plays_only() {
    let mut fixture = load(&root().join("scenarios/fixtures"), "ada").unwrap();
    let mut second = fixture.characters[0].clone();
    (second.slot, second.name) = (1, "Ada2".into());
    fixture.characters.push(second);
    assert_eq!(fixture.slot(None), Ok(0));
    assert_eq!(fixture.slot(Some(1)), Ok(1));
    assert_eq!(fixture.slot(Some(3)), Err(FixtureError::NoCharacter(3)));
    let placed = fixture.placed(
        1,
        Place {
            map: Some(2),
            x: Some(3),
            y: Some(4),
        },
    );
    assert_eq!((placed.characters[0].map, placed.characters[1].map), (Some(1), Some(2)));
    // As JSON for `fixture.apply`: what was not given stays out.
    let json = placed.to_json();
    assert_eq!(json["characters"][1]["x"], 3);
    assert!(json["characters"][0].get("class").is_none());
    assert!(json.get("role").is_none());
}

/// The simulator checks a fixture whole before it writes anything, as `fixture.apply` does: a refused fixture leaves
/// no account behind, and the next accounts and characters get the numbers they would have had.
#[test]
fn a_refused_fixture_leaves_nothing_in_the_simulator() {
    use scenario::backend::Backend;
    use scenario::backend::sim::SimBackend;
    let dir = root().join("scenarios/fixtures");
    let mut backend = SimBackend::new(content(), None).unwrap();
    assert_eq!(backend.apply(&load(&dir, "ada").unwrap()).unwrap().account, 1);
    let mut taken = load(&dir, "bo").unwrap();
    taken.account = "scn_other".into();
    taken.characters[0].name = "ADA".into();
    assert!(
        backend.apply(&taken).is_err(),
        "the name is taken without regard to case"
    );
    let mut fresh = taken.clone();
    fresh.characters[0].name = "Other".into();
    fresh.password = None;
    assert!(
        backend.apply(&fresh).is_err(),
        "the refused fixture made no account: a new one needs a password"
    );
    let bo = load(&dir, "bo").unwrap();
    assert_eq!(backend.apply(&bo).unwrap().account, 2, "no number was used");
    let entered = backend.enter(&bo, 0, 1).unwrap();
    assert_eq!(entered.character, 2, "no character number was used");
}

#[test]
fn a_character_wears_and_carries_exactly_the_items_it_lists() {
    let fixture = load(&root().join("scenarios/fixtures"), "geared").unwrap();
    let geared = &fixture.characters[0];
    let record = geared.record(CharacterId::new(1), 40, &content()).unwrap();
    let items: Vec<(String, u64, u32, u16)> = record
        .items
        .items
        .iter()
        .map(|(place, item)| (place.to_string(), item.id.get(), item.vnum.get(), item.amount))
        .collect();
    let expected = [
        ("worn main_weapon", 40, 1, 1),
        ("worn secondary_weapon", 41, 8, 1),
        ("worn armor", 42, 12, 1),
        ("worn ring", 43, 30, 1),
        // In their definitions' pockets: the first free slot, or the one asked for.
        ("etc 0", 44, 1002, 5),
        ("equipment 3", 45, 12, 1),
    ]
    .map(|(place, id, vnum, amount)| (place.to_owned(), id, vnum, amount));
    assert_eq!(items, expected);
    let weapon = &record.items.items[0].1;
    assert_eq!((weapon.rarity.get(), weapon.upgrade), (7, 13));
    let lines = weapon.lines.as_deref().unwrap();
    assert_eq!(lines.shell.as_ref().map(|shell| shell.lines.len()), Some(2));
    assert_eq!(lines.runes.as_ref().map(|runes| runes.level), Some(2));
    assert_eq!(
        record.items.tattoos.map(|t| t.map(|t| (t.skill.get(), t.level))),
        [Some((700, 3)), Some((702, 9))]
    );

    // Each refusal of `fixture.apply`'s item rules.
    let refused = |edit: &dyn Fn(&mut scenario::fixture::FixtureCharacter)| {
        let mut wrong = geared.clone();
        edit(&mut wrong);
        match wrong.record(CharacterId::new(1), 1, &content()) {
            Err(FixtureError::Invalid(why)) => why,
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(
        refused(&|c| c.items[0].vnum = 4242),
        "an item of a character does not exist in the content"
    );
    assert_eq!(
        refused(&|c| c.items[0].worn = Some("armor".into())),
        "an item cannot be worn in that slot"
    );
    assert_eq!(
        refused(&|c| c.items[0].amount = Some(2)),
        "an item's amount is 0 or above its stack (1 for what is worn)"
    );
    assert_eq!(
        refused(&|c| c.items[0].upgrade = Some(14)),
        "an item's upgrade is above +13"
    );
    assert_eq!(
        refused(&|c| c.items[5].slot = Some(48)),
        "an item's pocket slot is beyond the pocket"
    );
    assert_eq!(
        refused(&|c| c.items[1].worn = Some("main_weapon".into())),
        "an item cannot be worn in that slot"
    );
    assert_eq!(refused(&|c| c.tattoos[0].level = 10), "a tattoo's level is above 9");
    assert_eq!(
        refused(&|c| c.tattoos[1].skill = 701),
        "a character has two tattoos of one design"
    );
    assert_eq!(
        refused(&|c| c.tattoos[0].skill = 1),
        "a tattoo's skill is not a tattoo of the content"
    );
}
