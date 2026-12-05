//! `stats.schema` and the names (`api.md` §5): the spec's generated table is current, units come from names, and
//! every name the schema lists is a target `stats.get` takes.

use effects::StatId;
use system_stats::api;

#[test]
fn the_specs_schema_table_is_current() {
    let document = include_str!("../../../../docs/spec/stats/api.md");
    let current = api::splice(document, &api::schema_table()).expect("the spec has the generated markers");
    assert!(
        current == document,
        "docs/spec/stats/api.md is stale: run `cargo run -p system-stats --example schema`"
    );
}

#[test]
fn units_come_from_the_names() {
    for (name, unit) in [
        ("attack.flat.melee", "points"),
        ("hit.pct", "percent"),
        ("crit.chance", "percent"),
        ("hit.guaranteed_chance", "percent"),
        ("resist.fire", "percent"),
        ("dmg.base.s_pct", "percent"),
        ("dmg.base.flat", "points"),
        ("hp.max", "points"),
    ] {
        assert_eq!(api::unit(name), unit, "{name}");
    }
}

#[test]
fn every_stat_is_a_target_by_its_name_and_unknown_names_are_not() {
    for &stat in StatId::ALL {
        assert!(api::target_named(stat.name()).is_some(), "{}", stat.name());
    }
    assert!(api::target_named("attack.flat.nothing").is_none());
    assert!(api::target_named("").is_none());
}

#[test]
fn the_schema_answer_names_its_version_and_every_stat() {
    let schema = api::schema();
    assert!(schema.starts_with(&format!("{{\"schema\":{}", api::SCHEMA)), "{schema}");
    for &stat in StatId::ALL {
        assert!(
            schema.contains(&format!("\"name\":\"{}\"", stat.name())),
            "{}",
            stat.name()
        );
    }
}
