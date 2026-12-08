//! The pure rules of the groups: a chat line's cut, the bars' percentages.

use system_groups::bars::percent;
use system_groups::chat::cut;

/// A line is trimmed, cut to its characters (a `^` is a space and counts as one), and dropped when blank.
#[test]
fn a_group_line_is_trimmed_and_cut() {
    assert_eq!(cut("  hello^there ", 60), Some("hello^there"));
    assert_eq!(cut("^^ ^", 60), None, "blank");
    assert_eq!(cut("", 60), None);
    assert_eq!(cut("abcdef", 3), Some("abc"));
    assert_eq!(cut("ab cdef", 3), Some("ab"), "a cut ending on a space is trimmed");
    assert_eq!(cut("äöüß", 2), Some("äö"), "characters, not bytes");
    let long = "x".repeat(80);
    assert_eq!(cut(&long, 60).map(str::len), Some(60), "the official 60");
}

/// HP and MP in percent: 0 at none, at least 1 while any is left, at most 100, 100 without a maximum.
#[test]
fn bar_percentages() {
    assert_eq!(percent(0, 100), 0);
    assert_eq!(percent(1, 1000), 1);
    assert_eq!(percent(50, 100), 50);
    assert_eq!(percent(200, 100), 100);
    assert_eq!(percent(5, 0), 100);
}
