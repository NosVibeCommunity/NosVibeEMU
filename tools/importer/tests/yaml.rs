//! The YAML of the reference server's portal files, read by the importer's small reader. The samples are written
//! here in the two styles its own files use (block items and flow items); the numbers are made up.

use importer::portals::yaml::{Field, Item, Scalar, YamlError, YamlErrorKind, read};

fn text(value: &str) -> Scalar {
    Scalar::Text(value.to_owned())
}

/// The keys and values of the items, without lines.
fn pairs(items: &[Item]) -> Vec<Vec<(&str, Scalar)>> {
    items
        .iter()
        .map(|item| {
            item.fields
                .iter()
                .map(|Field { key, value, .. }| (key.as_str(), value.clone()))
                .collect()
        })
        .collect()
}

fn error(text: &str) -> YamlError {
    read(text).unwrap_err()
}

#[test]
fn block_items_under_an_indented_or_flush_list() {
    let indented = "\
portals:
    - destination_map_id: 20
      destination_map_x: 4
      source_map_id: 10   # a comment after a value
      type: -1

    - source_map_id: 11
      is_disabled: true
";
    let items = read(indented).unwrap();
    assert_eq!(
        pairs(&items),
        [
            vec![
                ("destination_map_id", text("20")),
                ("destination_map_x", text("4")),
                ("source_map_id", text("10")),
                ("type", text("-1")),
            ],
            vec![("source_map_id", text("11")), ("is_disabled", text("true"))],
        ]
    );
    assert_eq!((items[0].line, items[0].fields[2].line, items[1].line), (2, 4, 7));
    let flush = "portals:\n- source_map_id: 10\n  type: 0\n";
    assert_eq!(
        pairs(&read(flush).unwrap()),
        [vec![("source_map_id", text("10")), ("type", text("0"))]]
    );
}

#[test]
fn flow_items_and_quoted_or_empty_values() {
    let flow = "\
# portals of map 10
---
portals:
- {destination_map_id: 1, destination_map_x: 79, source_map_id: 2, type: -1, is_disabled: true}
- {source_map_id: '3', raid_type: \"\", map_name_id: ~, type:}
-
  source_map_id: 4
";
    assert_eq!(
        pairs(&read(flow).unwrap()),
        [
            vec![
                ("destination_map_id", text("1")),
                ("destination_map_x", text("79")),
                ("source_map_id", text("2")),
                ("type", text("-1")),
                ("is_disabled", text("true")),
            ],
            vec![
                ("source_map_id", text("3")),
                ("raid_type", text("")),
                ("map_name_id", Scalar::Null),
                ("type", Scalar::Null)
            ],
            vec![("source_map_id", text("4"))],
        ]
    );
}

#[test]
fn an_empty_list_has_no_items() {
    for empty in [
        "portals: []\n",
        "portals:\n",
        "portals: ~\n",
        "portals: null\n",
        "portals: NULL # none\n",
        "\u{feff}portals:\n# nothing yet\n",
    ] {
        assert_eq!(read(empty).unwrap(), [], "{empty:?}");
    }
}

/// Council round 1 of Phase 2: an explicit null opened the list, so items after `portals: null` were read although
/// the YAML is invalid (a key cannot have a null value and items at once). Only an empty value opens the list; a null
/// is an empty file, like `[]`.
#[test]
fn items_after_an_explicit_null_or_empty_list_are_refused() {
    for null in ["~", "null", "Null", "NULL", "[]"] {
        let text = format!("portals: {null}\n- type: 1\n");
        let YamlError { line, kind } = error(&text);
        assert_eq!((line, kind), (2, YamlErrorKind::Unsupported), "{text:?}");
    }
}

#[test]
fn what_is_not_a_flat_list_of_scalars_is_refused_at_its_line() {
    let kind = |text: &str| {
        let YamlError { line, kind } = error(text);
        (line, kind)
    };
    assert_eq!(kind(""), (1, YamlErrorKind::MissingList));
    assert_eq!(kind("# only a comment\n"), (1, YamlErrorKind::MissingList));
    assert_eq!(
        kind("teleporters: []\n"),
        (1, YamlErrorKind::UnknownKey("teleporters".to_owned()))
    );
    assert_eq!(
        kind("portals: []\nportals: []\n"),
        (2, YamlErrorKind::DuplicateKey("portals".to_owned()))
    );
    assert_eq!(
        kind("portals:\n- type: 1\n  type: 2\n"),
        (3, YamlErrorKind::DuplicateKey("type".to_owned()))
    );
    assert_eq!(
        kind("portals:\n- {type: 1, type: 2}\n"),
        (2, YamlErrorKind::DuplicateKey("type".to_owned()))
    );
    // A nested value, a nested list, a field out of line with the first.
    assert_eq!(kind("portals:\n- source:\n    map: 1\n").1, YamlErrorKind::Unsupported);
    assert_eq!(kind("portals:\n- type: 1\n  - 2\n").1, YamlErrorKind::Unsupported);
    assert_eq!(
        kind("portals:\n  - type: 1\n     source_map_id: 2\n"),
        (3, YamlErrorKind::Unsupported)
    );
    // Items of one list at two indentations.
    assert_eq!(
        kind("portals:\n  - type: 1\n- type: 2\n"),
        (3, YamlErrorKind::Unsupported)
    );
    // Anchors, aliases, block scalars, flow lists and multi-line flow items.
    assert_eq!(kind("portals:\n- type: &a 1\n").1, YamlErrorKind::Unsupported);
    assert_eq!(kind("portals:\n- type: *a\n").1, YamlErrorKind::Unsupported);
    assert_eq!(kind("portals:\n- type: |\n").1, YamlErrorKind::Unsupported);
    assert_eq!(kind("portals:\n- {type: [1]}\n").1, YamlErrorKind::Unsupported);
    assert_eq!(
        kind("portals:\n- {type: 1,\n   source_map_id: 2}\n").1,
        YamlErrorKind::Unsupported
    );
    assert_eq!(kind("portals: [{type: 1}]\n").1, YamlErrorKind::Unsupported);
    // A second document.
    assert_eq!(kind("portals: []\n---\n").1, YamlErrorKind::Unsupported);
    assert_eq!(kind("portals:\n\t- type: 1\n"), (2, YamlErrorKind::Tab));
    assert_eq!(kind("portals:\n- type: '1\n"), (2, YamlErrorKind::UnclosedQuote));
    assert_eq!(kind("portals:\n- {type: \"1}\n"), (2, YamlErrorKind::UnclosedQuote));
}

/// Review of PR #4: a space before the colon (`type : -1`, keys aligned by hand) is valid YAML; one such key stopped the
/// whole import. A tab after the colon separates too.
#[test]
fn a_key_may_have_spaces_before_its_colon() {
    let block = "portals:\n  - type : -1\n    source_map_id\t:\t10\n";
    let flow = "portals:\n  - {type : -1, source_map_id :\t10}\n";
    for file in [block, flow] {
        let items = read(file).unwrap_or_else(|e| panic!("{file:?}: {e:?}"));
        assert_eq!(
            pairs(&items),
            vec![vec![("type", text("-1")), ("source_map_id", text("10"))]],
            "{file:?}"
        );
    }
}

/// Council round 2 of Phase 2: empty entries of a flow item were dropped anywhere, so a doubled comma between two
/// fields was read although YAML refuses it. Only `{}` and one comma after the last field are allowed.
#[test]
fn a_flow_item_takes_no_empty_entry_between_fields() {
    for allowed in [
        "- {}",
        "- { }",
        "- {type: 1,}",
        "- {type: 1, }",
        "- {type: 1, source_map_id: 2 ,}",
    ] {
        let text = format!("portals:\n{allowed}\n");
        assert!(read(&text).is_ok(), "{text:?}");
    }
    for refused in [
        "- {type: 1,, source_map_id: 2}",
        "- {type: 1, , source_map_id: 2}",
        "- {, type: 1}",
        "- {,}",
        "- {type: 1,,}",
        "- {type: 1, ,}",
    ] {
        let text = format!("portals:\n{refused}\n");
        let YamlError { line, kind } = error(&text);
        assert_eq!((line, kind), (2, YamlErrorKind::Unsupported), "{text:?}");
    }
}

#[test]
fn a_hash_inside_a_quote_or_a_word_is_not_a_comment() {
    let items = read("portals:\n- {a: 'x # y', b: c#d} # end\n").unwrap();
    assert_eq!(pairs(&items), [vec![("a", text("x # y")), ("b", text("c#d"))]]);
}

/// Council round 3 of Phase 2: a plain value was taken whole up to the line's end, so `raid_type: 1: 2` was read as
/// the text `1: 2`, although YAML refuses a `: ` inside a plain scalar (it would open a mapping there). A plain value
/// with a colon followed by a space, or ending in one, is refused; a colon inside a word (`a:b`) and inside quotes
/// stays text.
#[test]
fn a_plain_value_takes_no_mapping_colon() {
    for refused in [
        "- raid_type: 1: 2",
        "- raid_type: 1:",
        "- raid_type: a:\tb",
        "- {raid_type: 1: 2}",
        "- {raid_type: 1:, type: 2}",
        "- type: 1\n  raid_type: x: y",
    ] {
        let text = format!("portals:\n{refused}\n");
        let YamlError { line, kind } = error(&text);
        assert_eq!(kind, YamlErrorKind::Unsupported, "{text:?}");
        assert_eq!(line, 1 + refused.lines().count(), "{text:?}");
    }
    let items = read("portals:\n- {a: 'x: y', b: c:d}\n- e: \"f: g\"\n").unwrap();
    assert_eq!(
        pairs(&items),
        [vec![("a", text("x: y")), ("b", text("c:d"))], vec![("e", text("f: g"))]]
    );
}
