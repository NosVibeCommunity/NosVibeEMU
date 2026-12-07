//! `importer social-data` (`docs/spec/content/import.md` §18): the reference data's family and NosBazaar
//! configuration into `families.toml` and `bazaar.toml`, keeping what the reference does not hold.

use crate::support::Scratch;
use content::FamilyUpgradeKind;
use importer::cli::run;
use std::ffi::OsString;
use std::path::Path;
use std::process::ExitCode;

const FAMILY: &str = "\
# a synthetic reference configuration\r
creation_is_group_required: false\r
creation_group_members_required: 3\r
creation_price: 2500\r
minimum_name_length: 4\r
maximum_name_length: 12\r
deputy_limit: 2\r
keeper_limit: 999\r
time_between_family_rejoin: 2.00:00:00\r
default_membership_capacity: 20\r
upgrades:\r
- upgrade_type: INCREASE_ATTACK_DEFENSE\r
  upgrade_level: 1 # level 2\r
  value: 3\r
- upgrade_type: INCREASE_ATTACK_DEFENSE\r
  upgrade_level: 0\r
  value: 1\r
- upgrade_type: INCREASE_FAMILY_WAREHOUSE\r
  upgrade_level: 0\r
  value: 4\r
- upgrade_type: INCREASE_FAMILY_WAREHOUSE\r
  upgrade_level: 1\r
  value: 8\r
- upgrade_type: INCREASE_FAMILY_MEMBERS_LIMIT\r
  upgrade_level: 0\r
  value: 9\r
levels:\r
- level: 1\r
  experience_range:\r
    minimum: 0\r
    maximum: 49\r
- level: 2\r
  experience_range:\r
    minimum: 50\r
    maximum: 9223372036854775806\r
";

const BAZAAR: &str = "maximum_listed_items: 4\nmaximum_listed_items_medal: 90\ndelay_client_between_requests_in_secs: \
                      2\ndelay_server_between_requests_in_secs: 1\nitems_per_index: 6\n";

fn synthetic() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../synthetic-content"))
}

fn command(scratch: &Scratch) -> ExitCode {
    let args: Vec<OsString> = vec![
        "social-data".into(),
        scratch.path("ref").into(),
        scratch.path("content").into(),
    ];
    run(&args)
}

/// The values the reference holds replace the destination's; the rest of each file (the texts, the awards, the eggs;
/// the fees, the medal tier, the categories) stays the destination's.
#[test]
fn the_reference_configuration_becomes_the_two_files() {
    let scratch = Scratch::new("social-data");
    scratch.copy(synthetic(), "content");
    scratch.write("ref/systems/family_configuration.yaml", FAMILY);
    scratch.write("ref/systems/bazaar_configuration.yaml", BAZAAR);
    assert_eq!(command(&scratch), ExitCode::SUCCESS);
    let content = content::load(&scratch.path("content")).unwrap_or_else(|refused| panic!("{refused}"));
    let families = content.family_rules();
    assert_eq!(families.create().fee, 2500);
    assert_eq!(
        (families.create().name_min_chars, families.create().name_max_chars),
        (4, 12)
    );
    assert_eq!(families.members().rejoin_cooldown_hours, 48);
    assert_eq!(families.max_level(), 2);
    assert_eq!(families.level_of(50), 2);
    assert_eq!(families.upgrade_value(FamilyUpgradeKind::AttackDefence, 2), Some(3));
    assert_eq!(families.upgrade_value(FamilyUpgradeKind::Members, 1), Some(9));
    // Kept: the base capacity (not the reference's 20), the texts, the eggs.
    assert_eq!(families.members().base_capacity, 5);
    assert_eq!(families.texts().today_min_level, 5);
    assert_eq!(families.faction_eggs().count(), 2);
    let bazaar = content.bazaar_rules();
    assert_eq!(bazaar.doc().page_size, 6);
    assert_eq!(
        (bazaar.doc().request_throttle_ms, bazaar.doc().list_throttle_ms),
        (1000, 2000)
    );
    assert_eq!(bazaar.tier(false).max_listings, 4);
    // Kept: the medal limit (the client's text, not the reference's 90), the medals, the categories.
    assert_eq!(bazaar.tier(true).max_listings, 5);
    assert!(bazaar.category(5).is_some());
    assert_eq!(bazaar.doc().medal.len(), 1);
}

/// A destination without the files gets the official values for what the reference does not hold.
#[test]
fn without_the_files_the_rest_is_the_official_values() {
    let scratch = Scratch::new("social-data-official");
    scratch.copy(synthetic(), "content");
    std::fs::remove_file(scratch.path("content/families.toml")).unwrap();
    std::fs::remove_file(scratch.path("content/bazaar.toml")).unwrap();
    scratch.write("ref/systems/family_configuration.yaml", FAMILY);
    scratch.write("ref/systems/bazaar_configuration.yaml", BAZAAR);
    // The official medals and eggs are the client's items, which the synthetic content does not hold: refused,
    // nothing written.
    assert_eq!(command(&scratch), ExitCode::FAILURE);
    assert!(!scratch.path("content/families.toml").exists());
    let converted =
        importer::social::convert(&Folder(&scratch), &content::load(&scratch.path("content")).unwrap()).unwrap();
    let text = String::from_utf8(converted.files["bazaar.toml"].clone()).unwrap();
    assert!(
        text.contains("\n[[medal]]\ndays = 30\nitem = 5060\ntier = \"gold\"\n"),
        "{text}"
    );
    let text = String::from_utf8(converted.files["families.toml"].clone()).unwrap();
    assert!(text.starts_with("# The family rules"), "{text}");
    assert!(text.contains("faction_eggs = [1626, 1627]"), "{text}");
    assert!(
        converted
            .report
            .contains("not converted, systems/family_configuration.yaml: default_membership_capacity = 20")
    );
    assert!(converted.report.contains("maximum_listed_items_medal = 90"));
}

/// A missing file or key, or an upgrade type the client does not have, writes nothing.
#[test]
fn a_missing_file_or_key_writes_nothing() {
    let scratch = Scratch::new("social-data-missing");
    scratch.copy(synthetic(), "content");
    scratch.write("ref/systems/bazaar_configuration.yaml", BAZAAR);
    assert_eq!(command(&scratch), ExitCode::FAILURE);
    scratch.write(
        "ref/systems/family_configuration.yaml",
        FAMILY
            .replace("creation_price: 2500\r\n", "")
            .replace("INCREASE_FAMILY_WAREHOUSE", "WAREHOUSE"),
    );
    let errors =
        importer::social::convert(&Folder(&scratch), &content::load(&scratch.path("content")).unwrap()).unwrap_err();
    assert_eq!(errors.len(), 3, "{errors:?}");
    assert!(errors[0].contains("`creation_price`"), "{errors:?}");
    assert!(errors[1].contains("`WAREHOUSE`"), "{errors:?}");
    let before = std::fs::read(scratch.path("content/families.toml")).unwrap();
    assert_eq!(command(&scratch), ExitCode::FAILURE);
    assert_eq!(std::fs::read(scratch.path("content/families.toml")).unwrap(), before);
}

/// The reference folder of a scratch directory.
struct Folder<'a>(&'a Scratch);

impl importer::reference::Files for Folder<'_> {
    fn list(&self, _folder: &str) -> Result<Vec<String>, String> {
        Ok(Vec::new())
    }

    fn read(&self, relative: &str) -> Result<String, String> {
        std::fs::read_to_string(self.0.path(&format!("ref/{relative}"))).map_err(|error| error.to_string())
    }
}
