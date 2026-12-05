//! Packet shapes: every line of the golden transcripts whose header has a shape fits it, so a shape cannot drift
//! from its packet; a line that does not fit is refused.

use crate::support::root;
use scenario::shapes::{FieldValue, SHAPES, ShapeError, shape_of};

#[test]
fn every_received_line_of_the_golden_transcripts_fits_its_shape() {
    let mut read = std::collections::BTreeSet::new();
    let dir = root().join("scenarios");
    let mut files = vec![dir];
    while let Some(path) = files.pop() {
        if path.is_dir() {
            files.extend(std::fs::read_dir(&path).unwrap().map(|e| e.unwrap().path()));
            continue;
        }
        if path.extension().is_none_or(|e| e != "transcript") {
            continue;
        }
        for line in std::fs::read_to_string(&path).unwrap().lines() {
            let Some((_, packet)) = line.split_once(" < ") else {
                continue;
            };
            if let Some(shape) = shape_of(packet) {
                shape
                    .read(packet)
                    .unwrap_or_else(|e| panic!("{}: {packet}: {e:?}", path.display()));
                read.insert(shape.header);
            }
        }
    }
    for shape in SHAPES {
        assert!(
            read.contains(shape.header),
            "no golden line checks `{}`'s shape",
            shape.header
        );
    }
}

#[test]
fn shapes_are_unique_and_name_each_field_once() {
    for (index, shape) in SHAPES.iter().enumerate() {
        assert!(
            SHAPES[..index]
                .iter()
                .all(|other| (other.header, other.layout) != (shape.header, shape.layout)),
            "{}",
            shape.header
        );
        for (at, field) in shape.fields.iter().enumerate() {
            assert!(
                shape.fields[..at].iter().all(|f| f.name != field.name),
                "{}.{}",
                shape.header,
                field.name
            );
            for reserved in ["header", "line", "words"] {
                assert_ne!(field.name, reserved, "{}", shape.header);
            }
        }
    }
}

#[test]
fn a_line_that_does_not_fit_is_refused() {
    let out = shape_of("out 1 7").unwrap();
    assert_eq!(
        out.read("out 1 7").unwrap(),
        [("kind", FieldValue::Integer(1)), ("id", FieldValue::Integer(7))]
    );
    assert!(matches!(
        out.read("out 1 7 9"),
        Err(ShapeError::Decode(_) | ShapeError::WordCount)
    ));
    assert!(matches!(
        out.read("out 1"),
        Err(ShapeError::Decode(_) | ShapeError::WordCount)
    ));
    let cmap = shape_of("c_map 0 1001 1").unwrap();
    assert_eq!(
        cmap.read("c_map 0 1001 1").unwrap()[2],
        ("entering", FieldValue::Bool(true))
    );
    // A chat line keeps its spaces.
    let say = shape_of("say 1 4 12 hello there").unwrap();
    assert_eq!(
        say.read("say 1 4 12 hello there").unwrap()[3],
        ("message", FieldValue::Text("hello there"))
    );
    // `in` has a layout per kind: a monster's that does not fit its layout is refused.
    assert!(shape_of("in 9 333 5 7 2").is_none(), "no ground item layout yet");
    assert!(shape_of("in 3 333 5 7 2").unwrap().read("in 3 333 5 7 2").is_err());
    assert!(shape_of("lev 1 0").is_none());
}
