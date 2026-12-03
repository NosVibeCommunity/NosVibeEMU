//! The compile-time rules of `#[derive(Packet)]` (plan §10.1), tested on the macro's model of its input: a proc-macro
//! crate cannot export the checks, so this binary includes the model's source. That the rules are wired into the
//! macro is shown by the `packets` crate, whose every packet goes through them.

#[allow(dead_code, reason = "the macro uses parts of the model these tests do not")]
#[path = "../src/model.rs"]
mod model;

use model::{Attr, Body, Field, Input, Shape, Variant, check};

fn field(name: &str, ty: &str) -> Field<()> {
    // The last path segment of the type and of its first argument, as the macro's reader finds them.
    let (outer, inner) = match ty.split_once('<') {
        Some((outer, args)) => (outer, args.trim_end_matches('>').split('<').next()),
        None => (ty, None),
    };
    let last = |path: &str| path.rsplit("::").next().unwrap_or(path).trim().to_owned();
    Field {
        name: name.to_owned(),
        ty: ty.to_owned(),
        outer: last(outer),
        inner: inner.map(last).filter(|i| !i.starts_with('\'')),
        via: None,
        rest: false,
        span: (),
    }
}

fn packet(fields: Vec<Field<()>>) -> Input<()> {
    Input {
        name: "Test".to_owned(),
        lifetime: Some("a".to_owned()),
        unsupported_generics: None,
        header: Some(Attr {
            value: "test".to_owned(),
            span: (),
        }),
        separator: None,
        body: Body::Struct { fields, unit: false },
        span: (),
    }
}

fn message(input: &Input<()>) -> Option<String> {
    check(input).err().map(|e| e.message)
}

#[test]
fn shapes_follow_the_field_types() {
    assert_eq!(field("a", "u8").shape(), Shape::Required);
    assert_eq!(field("a", "Option<u8>").shape(), Shape::Optional);
    assert_eq!(field("a", "core::option::Option<u8>").shape(), Shape::Optional);
    assert_eq!(field("a", "Nullable<ItemVnum>").shape(), Shape::Nullable);
    assert_eq!(field("a", "Rest<'a>").shape(), Shape::Rest);
    assert_eq!(field("a", "proto::Rest<'a>").shape(), Shape::Rest);
    assert_eq!(field("a", "Option<Rest<'a>>").shape(), Shape::OptionalRest);
    let mut custom = field("a", "ChannelList<'a>");
    custom.rest = true;
    assert_eq!(custom.shape(), Shape::Rest);
}

#[test]
fn a_well_formed_packet_passes() {
    let input = packet(vec![
        field("a", "u8"),
        field("b", "Nullable<u32>"),
        field("c", "Option<u8>"),
        field("d", "Option<Rest<'a>>"),
    ]);
    assert_eq!(message(&input), None);
}

#[test]
fn optional_fields_come_last() {
    let input = packet(vec![field("a", "Option<u8>"), field("b", "u8")]);
    assert_eq!(
        message(&input).as_deref(),
        Some("`b` is required but follows the optional field `a`: optional fields come last")
    );
    // A nullable field is always present, so it may not follow an optional one either.
    let input = packet(vec![field("a", "Option<u8>"), field("b", "Nullable<u8>")]);
    assert!(message(&input).is_some());
}

#[test]
fn a_field_that_reads_to_the_end_is_last() {
    let input = packet(vec![field("a", "Rest<'a>"), field("b", "u8")]);
    assert_eq!(
        message(&input).as_deref(),
        Some("`a` reads to the end of the line: it must be the last field")
    );
    let input = packet(vec![field("a", "Option<Rest<'a>>"), field("b", "Option<u8>")]);
    assert!(message(&input).is_some());
    let mut custom = field("a", "ChannelList<'a>");
    custom.rest = true;
    let input = packet(vec![custom, field("b", "u8")]);
    assert!(message(&input).is_some());
}

#[test]
fn a_field_that_reads_to_the_end_cannot_travel_as_another_type() {
    let mut rest = field("a", "Rest<'a>");
    rest.via = Some("u32".to_owned());
    assert!(message(&packet(vec![rest])).is_some());
}

#[test]
fn headers_and_separators_are_checked() {
    for bad in ["", "two words", "a^b"] {
        let mut input = packet(Vec::new());
        input.header = Some(Attr {
            value: bad.to_owned(),
            span: (),
        });
        assert!(message(&input).is_some(), "header {bad:?}");
    }
    let mut sub = packet(Vec::new());
    sub.header = None;
    for (sep, ok) in [
        ('.', true),
        (':', true),
        ('|', true),
        (' ', false),
        ('^', false),
        ('a', false),
    ] {
        sub.separator = Some(Attr { value: sep, span: () });
        assert_eq!(message(&sub).is_none(), ok, "separator {sep:?}");
    }
    let mut both = packet(Vec::new());
    both.separator = Some(Attr { value: '.', span: () });
    assert!(message(&both).is_some());
}

#[test]
fn only_named_fields_and_one_lifetime_are_supported() {
    let mut input = packet(Vec::new());
    input.body = Body::TupleStruct;
    assert!(message(&input).is_some());
    let mut input = packet(Vec::new());
    input.unsupported_generics = Some(());
    assert!(message(&input).is_some());
}

fn variant(name: &str, discriminant: Option<&str>) -> Variant<()> {
    Variant {
        name: name.to_owned(),
        discriminant: discriminant.map(str::to_owned),
        has_fields: false,
        span: (),
    }
}

fn enumeration(repr: Option<&str>, variants: Vec<Variant<()>>) -> Input<()> {
    Input {
        name: "Kind".to_owned(),
        lifetime: None,
        unsupported_generics: None,
        header: None,
        separator: None,
        body: Body::Enum {
            repr: repr.map(str::to_owned),
            variants,
        },
        span: (),
    }
}

#[test]
fn an_enum_needs_an_integer_repr_and_explicit_numbers() {
    let good = enumeration(Some("u8"), vec![variant("A", Some("0")), variant("B", Some("-1"))]);
    assert_eq!(message(&good), None);
    assert!(message(&enumeration(None, vec![variant("A", Some("0"))])).is_some());
    assert!(message(&enumeration(Some("C"), vec![variant("A", Some("0"))])).is_some());
    assert!(message(&enumeration(Some("u8"), vec![variant("A", None)])).is_some());
    assert!(message(&enumeration(Some("u8"), Vec::new())).is_some());
    let mut with_fields = variant("A", Some("0"));
    with_fields.has_fields = true;
    assert!(message(&enumeration(Some("u8"), vec![with_fields])).is_some());
    let mut with_header = enumeration(Some("u8"), vec![variant("A", Some("0"))]);
    with_header.header = Some(Attr {
        value: "x".to_owned(),
        span: (),
    });
    assert!(message(&with_header).is_some());
}
