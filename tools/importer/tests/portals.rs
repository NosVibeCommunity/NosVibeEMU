//! Converting the reference server's portal files (decision D21), on hand-written samples in its format.

use importer::portals::{self, ConvertError, Dropped, FieldError, Portal, SourceFile};

fn file(path: &str, text: &str) -> SourceFile {
    SourceFile {
        path: path.to_owned(),
        text: text.to_owned(),
    }
}

fn field_error(file: &str, line: usize, key: &str, error: FieldError) -> ConvertError {
    ConvertError::Field {
        file: file.to_owned(),
        line,
        key: key.to_owned(),
        error,
    }
}

const TWO_PORTALS: &str = "\
portals:
- source_map_id: 10
  source_map_x: 5
  source_map_y: 6
  destination_map_id: 20
  destination_map_x: 7
  destination_map_y: 8
  type: 2
- {source_map_id: 20, source_map_x: 1, source_map_y: 2, destination_map_id: 10, destination_map_x: -1, destination_map_y: -1, is_disabled: true}
";

/// Reference server, portal object: a missing `type` is 0, a missing `is_disabled` false; a destination of `-1, -1`
/// is a random cell (portal trigger).
#[test]
fn portals_are_converted_with_the_reference_servers_defaults() {
    let converted = portals::convert(vec![file("portals_10.yaml", TWO_PORTALS)]).unwrap();
    assert_eq!(
        converted.portals,
        [
            Portal {
                id: 1,
                file: "portals_10.yaml".to_owned(),
                line: 2,
                map: 10,
                cell: (5, 6),
                to_map: 20,
                to_cell: Some((7, 8)),
                kind: 2,
                disabled: false,
            },
            Portal {
                id: 2,
                file: "portals_10.yaml".to_owned(),
                line: 9,
                map: 20,
                cell: (1, 2),
                to_map: 10,
                to_cell: None,
                kind: 0,
                disabled: true,
            },
        ]
    );
    assert!(converted.dropped.is_empty());
}

/// Reference server: its portal files leave out values that are 0, and a missing coordinate is 0 (the stairs of a
/// dungeon's floors stand on row 0).
#[test]
fn a_missing_cell_coordinate_is_zero() {
    let text = "portals:\n- {source_map_id: 16, source_map_x: 57, destination_map_id: 15, destination_map_y: 24}\n";
    let converted = portals::convert(vec![file("portals_16.yaml", text)]).unwrap();
    let portal = &converted.portals[0];
    assert_eq!((portal.cell, portal.to_cell), ((57, 0), Some((0, 24))));
}

#[test]
fn portals_are_numbered_over_files_in_path_order() {
    let one = "portals:\n- {source_map_id: 1, source_map_x: 1, source_map_y: 1, destination_map_id: 2, destination_map_x: 1, destination_map_y: 1}\n";
    let two = one.replace("source_map_id: 1,", "source_map_id: 2,");
    let converted = portals::convert(vec![file("b/z.yml", &two), file("a.yaml", one), file("b/a.yaml", one)]).unwrap();
    let order: Vec<_> = converted
        .portals
        .iter()
        .map(|p| (p.id, p.file.as_str(), p.map))
        .collect();
    assert_eq!(order, [(1, "a.yaml", 1), (2, "b/a.yaml", 1), (3, "b/z.yml", 2)]);
}

/// The reference server's `raid_type` and `map_name_id` have no field in our documents: dropped and listed (open
/// question in `docs/spec/content/format.md`).
#[test]
fn fields_without_a_place_are_dropped_and_listed() {
    let text = "portals:\n- {source_map_id: 1, source_map_x: 1, source_map_y: 1, destination_map_id: 2, destination_map_x: 1, destination_map_y: 1, raid_type: 4, map_name_id: ~}\n";
    let converted = portals::convert(vec![file("p.yaml", text)]).unwrap();
    assert_eq!(
        converted.dropped,
        [Dropped {
            file: "p.yaml".to_owned(),
            line: 2,
            key: "raid_type"
        }]
    );
}

#[test]
fn every_wrong_field_of_every_file_is_listed_and_nothing_is_converted() {
    let bad = "\
portals:
- source_map_id: 70000
  source_map_x: -2
  destination_map_id:
  destination_map_x: -1
  destination_map_y: 3
  type: 200
  is_disabled: maybe
  colour: red
- {source_map_id: x1, source_map_x: 1, source_map_y: 1, destination_map_id: 1, destination_map_x: 1, destination_map_y: 1}
";
    let errors = portals::convert(vec![
        file("ok.yaml", TWO_PORTALS),
        file("bad.yaml", bad),
        file("worse.yaml", "items: []\n"),
    ])
    .unwrap_err();
    assert_eq!(
        errors[..8],
        [
            field_error("bad.yaml", 9, "colour", FieldError::Unknown),
            field_error("bad.yaml", 2, "source_map_id", FieldError::OutOfRange),
            field_error("bad.yaml", 3, "source_map_x", FieldError::OutOfRange),
            field_error("bad.yaml", 4, "destination_map_id", FieldError::Missing),
            field_error("bad.yaml", 7, "type", FieldError::OutOfRange),
            field_error("bad.yaml", 8, "is_disabled", FieldError::NotABoolean),
            field_error("bad.yaml", 2, "destination_map_x", FieldError::HalfRandom),
            field_error("bad.yaml", 10, "source_map_id", FieldError::NotAnInteger),
        ]
    );
    assert_eq!(errors.len(), 9);
    assert!(matches!(&errors[8], ConvertError::Yaml { file, .. } if file == "worse.yaml"));
    assert_eq!(
        errors[6].to_string(),
        "bad.yaml:2: destination_map_x is -1 while the other destination coordinate is not"
    );
}

#[test]
fn the_document_has_one_portal_entry_per_portal() {
    let converted = portals::convert(vec![file("portals_10.yaml", TWO_PORTALS)]).unwrap();
    let toml = portals::to_toml(&converted);
    assert!(toml.contains(
        "\n# portals_10.yaml:2\n[[portal]]\nid = 1\nmap = 10\nx = 5\ny = 6\nto_map = 20\nto_x = 7\nto_y = 8\ntype = 2\n"
    ));
    assert!(toml.contains(
        "\n# portals_10.yaml:9\n[[portal]]\nid = 2\nmap = 20\nx = 1\ny = 2\nto_map = 10\ntype = 0\ndisabled = true\n"
    ));
}
