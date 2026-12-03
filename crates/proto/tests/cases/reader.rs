//! The reader. Source of the line rules: the reference server's packet parser (runs of spaces are one separator; on
//! the channel `^` is a space too).

use proto::{DecodeErrorKind, Reader};

fn tokens(mut r: Reader<'_>) -> Vec<&str> {
    std::iter::from_fn(|| r.next_token()).collect()
}

#[test]
fn a_line_skips_runs_of_spaces() {
    assert_eq!(tokens(Reader::line("  a  b c ")), ["a", "b", "c"]);
    let mut r = Reader::line("a   ");
    assert_eq!(r.token(), Ok("a"));
    assert!(r.is_at_end());
    assert_eq!(r.token().map_err(|e| e.kind()), Err(DecodeErrorKind::UnexpectedEnd));
}

#[test]
fn a_caret_separates_only_on_the_channel() {
    assert_eq!(tokens(Reader::channel_line("#guri^4 5")), ["#guri", "4", "5"]);
    assert_eq!(tokens(Reader::line("#guri^4 5")), ["#guri^4", "5"]);
}

#[test]
fn a_nested_reader_keeps_empty_elements() {
    assert_eq!(tokens(Reader::nested("1..3.", b'.')), ["1", "", "3", ""]);
    assert_eq!(tokens(Reader::nested("", b'.')), [""]);
    assert_eq!(tokens(Reader::nested("a:b.c", b':')), ["a", "b.c"]);
}

#[test]
fn the_rest_of_a_line_starts_at_the_next_field() {
    let mut r = Reader::line("info  hello  world ");
    assert_eq!(r.token(), Ok("info"));
    assert_eq!(r.rest(), Some("hello  world "));
    assert!(r.is_at_end());
    assert_eq!(r.rest(), None);
    assert_eq!(Reader::line("   ").rest(), None);
}

#[test]
fn the_rest_of_a_nested_field_may_be_empty() {
    let mut r = Reader::nested("1.2.a.b", b'.');
    assert_eq!(r.token(), Ok("1"));
    assert_eq!(r.token(), Ok("2"));
    assert_eq!(r.rest(), Some("a.b"));
    assert_eq!(r.rest(), None);

    let mut r = Reader::nested("1.", b'.');
    assert_eq!(r.token(), Ok("1"));
    assert_eq!(r.rest(), Some(""));
}

#[test]
fn peek_does_not_consume() {
    let mut r = Reader::line("a b");
    assert_eq!(r.peek(), Some("a"));
    assert_eq!(r.token(), Ok("a"));
    assert_eq!(r.peek(), Some("b"));
}

#[test]
fn only_a_nested_reader_insists_on_being_read_to_its_end() {
    let mut nested = Reader::nested("1.2", b'.');
    assert_eq!(nested.token(), Ok("1"));
    assert_eq!(
        nested.finish().map_err(|e| e.kind()),
        Err(DecodeErrorKind::TrailingElements)
    );
    assert_eq!(nested.token(), Ok("2"));
    assert_eq!(nested.finish(), Ok(()));

    let mut line = Reader::line("1 2");
    assert_eq!(line.token(), Ok("1"));
    assert_eq!(line.finish(), Ok(()));
}
