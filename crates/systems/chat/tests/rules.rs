//! Chat's text rules (`docs/spec/chat/chat.md`): lines cut then trimmed, whisper bodies, item speaker texts, the mute's
//! time left. The flows across channels are the scenarios' (`scenarios/chat/`).

use system_chat::messages::{line, time_left};
use system_chat::speaker::{item_line, item_text};
use system_chat::whisper::split;

/// A line is read with `^` as a space, cut to its characters, then trimmed; nothing left is no line.
///
/// Source: reference servers, the say handler (cut to 60, then trimmed).
#[test]
fn a_line_is_cut_then_trimmed() {
    assert_eq!(line("hello^world", 60).as_deref(), Some("hello world"));
    assert_eq!(line("  hi  ", 60).as_deref(), Some("hi"));
    assert_eq!(line("abcdef", 3).as_deref(), Some("abc"));
    assert_eq!(line("ab  cdef", 3).as_deref(), Some("ab"), "cut first, then trimmed");
    assert_eq!(line("żółwie", 3).as_deref(), Some("żół"), "characters, not bytes");
    assert_eq!(line("   ", 60), None);
    assert_eq!(line("^^", 60), None);
}

/// A whisper's body: the name, then the text; no text (or no name) is no whisper (D160).
#[test]
fn a_whisper_body_is_a_name_and_a_text() {
    assert_eq!(split("Bob hello there"), Some(("Bob", "hello there")));
    assert_eq!(split("Bob^hello^there"), Some(("Bob", "hello^there")));
    assert_eq!(split(" Bob  hi"), Some(("Bob", "hi")));
    assert_eq!(split("Bob"), None);
    assert_eq!(split("Bob "), None);
    assert_eq!(split(""), None);
}

/// An item speaker's text: spaces as `|`, the item's name between the braces as `%s`; any text reads (D160: the
/// references crash on short slots and missing braces).
#[test]
fn an_item_speaker_text_reads_safely() {
    assert_eq!(item_text("look at {Sword} now"), "look|at|{%s}|now");
    assert_eq!(item_text("no braces here"), "no|braces|here");
    assert_eq!(item_text("} backwards {"), "}|backwards|{");
    assert_eq!(item_text("{"), "{");
    assert_eq!(item_text(""), "");
    assert_eq!(item_text("a{b}c{d}e"), "a{%s}e");
}

/// Review R1-6: an item speaker's line is cut to its characters but never inside the item's placeholder (the cut goes
/// before it), and an empty or blank one is no line (dropped before the speaker is spent).
#[test]
fn an_item_speaker_line_is_never_cut_inside_its_placeholder_nor_empty() {
    assert_eq!(
        item_line("look at {Sword} now", 60).as_deref(),
        Some("look|at|{%s}|now")
    );
    // `look|at|{%s}`: 12 characters; a cut at 9, 10 or 11 would split the placeholder.
    for max in 9..=11 {
        assert_eq!(
            item_line("look at {Sword} now", max).as_deref(),
            Some("look|at"),
            "cut at {max}"
        );
    }
    assert_eq!(item_line("look at {Sword} now", 12).as_deref(), Some("look|at|{%s}"));
    assert_eq!(
        item_line("50%s off", 3).as_deref(),
        Some("50"),
        "a typed %s is not split either"
    );
    assert_eq!(item_line("{Sword}", 2), None, "nothing left before the placeholder");
    assert_eq!(
        item_line("{Sword}", 4).as_deref(),
        Some("{%s}"),
        "the item alone is a line"
    );
    assert_eq!(item_line("", 60), None);
    assert_eq!(item_line("   ", 60), None);
    assert_eq!(item_line("^^ ^", 60), None);
}

/// The mute's time left, `hh:mm:ss`.
#[test]
fn the_time_left_reads_as_hours_minutes_seconds() {
    assert_eq!(time_left(3_723_000_000), "Remaining punishment duration: 01:02:03");
    assert_eq!(time_left(-5), "Remaining punishment duration: 00:00:00");
}
