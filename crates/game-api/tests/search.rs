//! The content searches' matching and paging (`game_api::search`, D177).

use game_api::search::Query;
use game_api::{Caller, CommandCall};

const USAGE: &str = "usage";

fn query(line: &str) -> Query {
    Query::of(
        &CommandCall {
            caller: Caller::Operator,
            role: None,
            args: line,
        },
        USAGE,
    )
    .expect("a query")
}

#[test]
fn matches_a_name_part_without_case_or_the_number() {
    let q = query("\ntext=SWORD");
    assert!(q.matches(1, "Practice Sword"));
    assert!(!q.matches(2, "Bow"));
    let q = query("\ntext=12");
    assert!(q.matches(12, "Bow"));
    assert!(!q.matches(13, "Bow"));
    assert!(q.matches(13, "Bow 12"), "a number also matches names holding it");
}

#[test]
fn pages_by_number_with_the_next_page() {
    let q = query("limit=2\ntext=a");
    let answer = q.answer(vec![(3, "c a"), (1, "a"), (2, "b a")]);
    assert_eq!(
        answer,
        r#"{"text":"a","count":3,"page":1,"pages":2,"next_page":2,"more":1,"matches":[{"vnum":1,"name":"a"},{"vnum":2,"name":"b a"}]}"#
    );
    let q = query("page=2 limit=2\ntext=a");
    let answer = q.answer(vec![(3, "c a"), (1, "a"), (2, "b a")]);
    assert_eq!(
        answer,
        r#"{"text":"a","count":3,"page":2,"pages":2,"next_page":null,"more":0,"matches":[{"vnum":3,"name":"c a"}]}"#
    );
}

#[test]
fn a_page_past_the_end_is_empty() {
    let q = query("page=9\ntext=a");
    assert_eq!(
        q.answer(vec![(1, "a")]),
        r#"{"text":"a","count":1,"page":9,"pages":1,"next_page":null,"more":0,"matches":[]}"#
    );
}

#[test]
fn a_trailing_page_word_is_the_page() {
    let q = query("\ntext=practice sword page=3");
    assert_eq!((q.text.as_str(), q.page), ("practice sword", 3));
}

#[test]
fn refuses_an_empty_text_page_zero_and_a_limit_out_of_range() {
    for line in ["\ntext=  ", "page=0\ntext=a", "limit=0\ntext=a", "limit=101\ntext=a"] {
        let call = CommandCall {
            caller: Caller::Operator,
            role: None,
            args: line,
        };
        assert!(Query::of(&call, USAGE).is_err(), "{line}");
    }
}

#[test]
fn names_are_quoted() {
    let q = query("\ntext=x");
    assert_eq!(
        q.answer(vec![(1, "x \"y\"")]),
        r#"{"text":"x","count":1,"page":1,"pages":1,"next_page":null,"more":0,"matches":[{"vnum":1,"name":"x \"y\""}]}"#
    );
}
