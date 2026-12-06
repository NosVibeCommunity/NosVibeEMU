//! The calculator's form, its cache key and its answer's rows (`damage-lab calc`).

use std::collections::BTreeMap;

use damage_lab::calc::{encode, key, rows, write_observed};
use damage_lab::case::Observed;

/// The form is URL-encoded as the cache was keyed (sorted fields; brackets, slashes and spaces escaped).
#[test]
fn the_form_encodes_sorted_and_escaped() {
    let form: BTreeMap<String, String> = [("buffs[76][id]", "116"), ("a b", "x/y")]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
    assert_eq!(encode(&form), "a+b=x%2Fy&buffs%5B76%5D%5Bid%5D=116");
}

/// The cache key is FNV-1a 64 of the body: the key of the first request sent (a level-1 adventurer on a chicken).
#[test]
fn the_cache_key_is_fnv1a_of_the_body() {
    assert_eq!(
        key("class=0&distance=3&gender=0&level=1&monster_id=333"),
        "2d32720f27db19f5"
    );
}

/// An answer's rows: the plain hit, then a proc's, with thousands separated by spaces.
#[test]
fn rows_read_each_line_of_the_answer() {
    let html = "<div class=\"dmg_table\"><div class=\"dmg_row\"><div class=\"dmg_min_max\">\n 1 008 ~ 1 008\n</div>\
        <div class=\"dmg_bonuses\">\n -\n</div></div><div class=\"dmg_row\"><div class=\"dmg_min_max\">1 161 ~ 1 162</div>\
        <div class=\"dmg_bonuses\"><p>Avec une probabilit\u{e9} de 10 %, la force d&#039;attaque augmente de 15 %.</p></div></div></div>";
    let rows = rows(html);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0], (Observed { min: 1008, max: 1008 }, "-".to_owned()));
    assert_eq!(rows[1].0, Observed { min: 1161, max: 1162 });
    assert!(rows[1].1.contains("force d'attaque augmente de 15 %"));
}

/// `--write` replaces the observation's own `observed` line, not another's.
#[test]
fn write_replaces_the_named_observation_only() {
    let text = "[[observation]]\nname = \"a\"\nobserved = { min = 1, max = 1 }\n\n[[observation]]\nname = \"b\"\nobserved = { min = 2, max = 2 }\n";
    let out = write_observed(text, "b", Observed { min: 5, max: 6 });
    assert_eq!(
        out.as_deref(),
        Some(
            "[[observation]]\nname = \"a\"\nobserved = { min = 1, max = 1 }\n\n[[observation]]\nname = \"b\"\nobserved = { min = 5, max = 6 }\n"
        )
    );
}
