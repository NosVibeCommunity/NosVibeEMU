//! Field codecs and the packet traits.

use core::num::NonZeroU8;

use proto::field::via;
use proto::{
    Blank, DecodeError, DecodeErrorKind, Field, Fields, Nullable, Packet, Reader, Rest, Writer, decode_line,
    encode_into,
};

fn decode<'a, T: Field<'a>>(line: &'a str) -> Result<T, DecodeErrorKind> {
    T::decode(&mut Reader::line(line)).map_err(|e| e.kind())
}

fn encode<'a, T: Field<'a>>(value: &T) -> String {
    let mut out = String::new();
    value.encode(&mut Writer::new(&mut out));
    out
}

#[test]
fn numbers_are_plain_decimal_within_their_type() {
    assert_eq!(decode::<u8>("255"), Ok(255));
    assert_eq!(decode::<u8>("007"), Ok(7));
    assert_eq!(decode::<u8>("256"), Err(DecodeErrorKind::InvalidNumber));
    assert_eq!(decode::<u8>("-1"), Err(DecodeErrorKind::InvalidNumber));
    assert_eq!(decode::<u8>("+1"), Err(DecodeErrorKind::InvalidNumber));
    assert_eq!(decode::<u8>("1a"), Err(DecodeErrorKind::InvalidNumber));
    assert_eq!(decode::<u8>(""), Err(DecodeErrorKind::UnexpectedEnd));
    assert_eq!(decode::<i8>("-128"), Ok(-128));
    assert_eq!(decode::<i8>("-129"), Err(DecodeErrorKind::InvalidNumber));
    assert_eq!(decode::<i8>("128"), Err(DecodeErrorKind::InvalidNumber));
    assert_eq!(decode::<i8>("-"), Err(DecodeErrorKind::InvalidNumber));
    assert_eq!(decode::<i8>("-0"), Ok(0));
    assert_eq!(decode::<i64>("-9223372036854775808"), Ok(i64::MIN));
    assert_eq!(
        decode::<i64>("9223372036854775808"),
        Err(DecodeErrorKind::InvalidNumber)
    );
    assert_eq!(decode::<u64>("18446744073709551615"), Ok(u64::MAX));
    assert_eq!(
        decode::<u64>("18446744073709551616"),
        Err(DecodeErrorKind::InvalidNumber)
    );
    assert_eq!(
        decode::<u64>("99999999999999999999999"),
        Err(DecodeErrorKind::InvalidNumber)
    );
}

#[test]
fn numbers_are_written_in_decimal() {
    assert_eq!(encode(&0_u8), "0");
    assert_eq!(encode(&u64::MAX), "18446744073709551615");
    assert_eq!(encode(&i64::MIN), "-9223372036854775808");
    assert_eq!(encode(&-1_i32), "-1");
}

#[test]
fn booleans_are_zero_or_one() {
    assert_eq!(decode::<bool>("0"), Ok(false));
    assert_eq!(decode::<bool>("1"), Ok(true));
    assert_eq!(decode::<bool>("2"), Err(DecodeErrorKind::InvalidValue));
    assert_eq!(encode(&true), "1");
}

#[test]
fn an_absent_nullable_is_minus_one() {
    assert_eq!(decode::<Nullable<u32>>("-1"), Ok(Nullable(None)));
    assert_eq!(decode::<Nullable<u32>>("-"), Ok(Nullable(None)));
    assert_eq!(decode::<Nullable<u32>>("12"), Ok(Nullable(Some(12))));
    assert_eq!(decode::<Nullable<u32>>("-2"), Err(DecodeErrorKind::InvalidNumber));
    assert_eq!(encode(&Nullable::<u32>(None)), "-1");
    assert_eq!(encode(&Nullable(Some(7_u32))), "7");
}

#[test]
fn an_option_is_read_only_when_the_line_goes_on() {
    assert_eq!(decode::<Option<u8>>(""), Ok(None));
    assert_eq!(decode::<Option<u8>>("  "), Ok(None));
    assert_eq!(decode::<Option<u8>>("3"), Ok(Some(3)));
    assert_eq!(decode::<Option<u8>>("x"), Err(DecodeErrorKind::InvalidNumber));
    assert_eq!(encode(&None::<u8>), "");
}

#[test]
fn rest_and_blank() {
    assert_eq!(decode::<Rest<'_>>(" a b "), Ok(Rest("a b ")));
    assert_eq!(decode::<Rest<'_>>(" "), Err(DecodeErrorKind::UnexpectedEnd));
    assert_eq!(decode::<Blank>(""), Ok(Blank));
    assert_eq!(encode(&Blank), "");
}

#[test]
fn a_value_travelling_as_another_type_is_checked_on_the_way_in() {
    let read = |line| via::decode::<u8, NonZeroU8>(&mut Reader::line(line)).map_err(|e| e.kind());
    assert_eq!(read("5"), Ok(NonZeroU8::new(5).unwrap()));
    assert_eq!(read("0"), Err(DecodeErrorKind::InvalidValue));
    assert_eq!(read("300"), Err(DecodeErrorKind::InvalidNumber));

    let read = |line| via::decode_nullable::<u8, NonZeroU8>(&mut Reader::line(line)).map_err(|e| e.kind());
    assert_eq!(read("-1"), Ok(Nullable(None)));
    assert_eq!(read("0"), Err(DecodeErrorKind::InvalidValue));

    let mut out = String::new();
    via::encode_nullable::<u8, NonZeroU8>(&Nullable(NonZeroU8::new(9)), &mut Writer::new(&mut out));
    assert_eq!(out, "9");
}

#[test]
fn an_error_names_the_innermost_field() {
    let error = DecodeError::new(DecodeErrorKind::InvalidValue)
        .in_field("inner")
        .in_field("outer");
    assert_eq!(error.field(), "inner");
    assert_eq!(error.to_string(), "invalid value in `inner`");
}

/// A packet written by hand, to test what `Packet` adds to `Fields`.
#[derive(Debug, PartialEq)]
struct Ping {
    count: Option<u8>,
}

impl<'a> Fields<'a> for Ping {
    fn encode_fields(&self, w: &mut Writer<'_>) {
        self.count.encode(w);
    }

    fn decode_fields(r: &mut Reader<'a>) -> Result<Self, DecodeError> {
        Ok(Self {
            count: Option::decode(r)?,
        })
    }
}

impl Packet<'_> for Ping {
    const HEADER: &'static str = "ping";
}

#[test]
fn a_packet_without_fields_ends_with_its_header() {
    let mut out = String::new();
    encode_into(&Ping { count: None }, &mut out);
    assert_eq!(out, "ping");
    out.clear();
    encode_into(&Ping { count: Some(3) }, &mut out);
    assert_eq!(out, "ping 3");
}

#[test]
fn a_line_is_decoded_only_under_its_header() {
    assert_eq!(decode_line::<Ping>("ping 3"), Ok(Ping { count: Some(3) }));
    assert_eq!(decode_line::<Ping>("ping"), Ok(Ping { count: None }));
    assert_eq!(
        decode_line::<Ping>("pong 3").map_err(|e| e.kind()),
        Err(DecodeErrorKind::WrongHeader)
    );
}
