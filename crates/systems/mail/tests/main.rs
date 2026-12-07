//! The tests of `system-mail` (`AGENTS.md` §5: one integration-test binary). The decisions are the realm's
//! (`crates/realm/tests/mail.rs`) and the stores' (`crates/persistence/tests/mail.rs`); the flows are the scenarios'
//! (`scenarios/mail/`).

use system_mail::notes::cut;

/// A note is cut by characters, never inside one (the client's texts are not ASCII only).
#[test]
fn notes_are_cut_by_characters() {
    assert_eq!(&*cut("héllo wörld", 7), "héllo w");
    assert_eq!(&*cut("short", 30), "short");
    assert_eq!(&*cut("", 30), "");
    assert_eq!(cut(&"é".repeat(250), 200).chars().count(), 200);
}
