//! The derive's behaviour on a probe packet that uses every feature: nested sub-packets, nullable and typed fields,
//! an optional tail and a rest-of-line field.

use ids::ItemVnum;
use proto::{DecodeErrorKind, Nullable, Rest, decode_line, encode_into};
use proto_derive::Packet;

#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "probe")]
struct Probe<'a> {
    first: u8,
    pair: Pair,
    #[packet(as = u32)]
    item: Nullable<ItemVnum>,
    #[packet(as = u32)]
    plain: ItemVnum,
    #[packet(as = u32)]
    optional_item: Option<ItemVnum>,
    tail: Option<Rest<'a>>,
}

#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(sep = '|')]
struct Pair {
    left: i8,
    right: Inner,
}

#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(sep = ',')]
struct Inner {
    flag: bool,
    count: Option<u16>,
}

fn text(probe: &Probe<'_>) -> String {
    let mut out = String::new();
    encode_into(probe, &mut out);
    out
}

#[test]
fn every_field_kind_in_order() {
    let probe = Probe {
        first: 1,
        pair: Pair {
            left: -2,
            right: Inner {
                flag: true,
                count: Some(9),
            },
        },
        item: Nullable(None),
        plain: ItemVnum::new(7),
        optional_item: Some(ItemVnum::new(3)),
        tail: Some(Rest("hello  world")),
    };
    let line = text(&probe);
    assert_eq!(line, "probe 1 -2|1,9 -1 7 3 hello  world");
    assert_eq!(decode_line::<Probe<'_>>(&line), Ok(probe));
}

#[test]
fn an_optional_tail_stops_at_the_first_absent_field() {
    let probe = Probe {
        first: 1,
        pair: Pair {
            left: 0,
            right: Inner {
                flag: false,
                count: None,
            },
        },
        item: Nullable(Some(ItemVnum::new(4))),
        plain: ItemVnum::new(7),
        optional_item: None,
        tail: Some(Rest("never written")),
    };
    let line = text(&probe);
    assert_eq!(line, "probe 1 0|0 4 7");
    let back = decode_line::<Probe<'_>>(&line).unwrap();
    assert_eq!(back.optional_item, None);
    assert_eq!(back.tail, None);
}

#[test]
fn a_sub_packet_must_be_read_to_its_end() {
    let error = decode_line::<Probe<'_>>("probe 1 0|0,1,2 4 7").unwrap_err();
    assert_eq!(error.kind(), DecodeErrorKind::TrailingElements);
    assert_eq!(error.field(), "Pair.right");
}

/// Fields named like the generated code's own bindings (the reader, the writer, the error, the optional value).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "names")]
struct Shadowing<'a> {
    r: u8,
    w: u8,
    e: &'a str,
    value: u16,
    nested: Shadowed,
    optional: Option<u8>,
}

#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(sep = '.')]
struct Shadowed {
    r: u8,
    nested: u8,
}

#[test]
fn fields_may_be_named_like_the_generated_bindings() {
    let packet = Shadowing {
        r: 1,
        w: 2,
        e: "three",
        value: 4,
        nested: Shadowed { r: 5, nested: 6 },
        optional: Some(7),
    };
    let mut line = String::new();
    encode_into(&packet, &mut line);
    assert_eq!(line, "names 1 2 three 4 5.6 7");
    assert_eq!(decode_line::<Shadowing<'_>>(&line), Ok(packet));
}

/// A field named by a raw identifier (`r#type`): the generated code must still compile and keep the name.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "raw")]
struct RawName {
    r#type: u8,
    r#r: u16,
}

#[test]
fn fields_may_have_raw_identifiers() {
    let packet = RawName { r#type: 3, r#r: 9 };
    let mut line = String::new();
    encode_into(&packet, &mut line);
    assert_eq!(line, "raw 3 9");
    assert_eq!(decode_line::<RawName>(&line), Ok(packet));
    let error = decode_line::<RawName>("raw x 9").unwrap_err();
    assert_eq!(error.field(), "RawName.type");
}
