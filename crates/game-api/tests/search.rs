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

/// Council R1-6: a page past the last showed "No match." for a search that has matches; it shows the last page.
#[test]
fn a_page_past_the_end_is_the_last_page() {
    let q = query("page=9\ntext=a");
    assert_eq!(
        q.answer(vec![(1, "a")]),
        r#"{"text":"a","count":1,"page":1,"pages":1,"next_page":null,"more":0,"matches":[{"vnum":1,"name":"a"}]}"#
    );
    let q = query("page=9 limit=2\ntext=a");
    assert_eq!(
        q.answer(vec![(1, "a"), (2, "a"), (3, "a")]),
        r#"{"text":"a","count":3,"page":2,"pages":2,"next_page":null,"more":0,"matches":[{"vnum":3,"name":"a"}]}"#
    );
    // No match at all: page 1 of 1, empty.
    assert_eq!(
        query("page=3\ntext=a").answer(Vec::new()),
        r#"{"text":"a","count":0,"page":1,"pages":1,"next_page":null,"more":0,"matches":[]}"#
    );
}

/// Council R1-6: a `$` line's page is what the chat shows whole, so its next page never skips a match the chat cut:
/// at most 18 matches whatever `limit` asks, a text of at most 60 characters, names cut to 100. MCP keeps its limit.
#[test]
fn a_chat_page_fits_the_chat() {
    let in_chat = |line: &str| {
        Query::of(
            &CommandCall {
                caller: Caller::Operator,
                role: Some(game_api::Role::GameMaster),
                args: line,
            },
            USAGE,
        )
    };
    let q = in_chat("limit=50\ntext=a").unwrap();
    assert_eq!((q.limit, q.in_chat), (18, true));
    let matches: Vec<(u64, &str)> = (1..=40).map(|n| (n, "a")).collect();
    let answer = q.answer(matches);
    assert_eq!(answer.matches("\"vnum\":").count(), 18, "{answer}");
    assert!(answer.contains("\"next_page\":2,\"more\":22,"), "{answer}");
    assert_eq!(query("limit=50\ntext=a").limit, 50, "MCP pages by its limit");
    assert!(in_chat(&format!("\ntext={}", "x".repeat(61))).is_err());
    assert!(in_chat(&format!("\ntext={}", "x".repeat(60))).is_ok());
    let long = "é".repeat(130);
    let shown = format!("{}…", "é".repeat(99));
    assert!(
        in_chat("\ntext=é")
            .unwrap()
            .answer(vec![(7, long.as_str())])
            .contains(&format!("\"name\":\"{shown}\""))
    );
    assert!(
        query("\ntext=é")
            .answer(vec![(7, long.as_str())])
            .contains(&format!("\"name\":\"{long}\""))
    );
}

#[test]
fn a_trailing_page_word_is_the_page() {
    let q = query("\ntext=practice sword page=3");
    assert_eq!((q.text.as_str(), q.page), ("practice sword", 3));
}

#[test]
fn in_game_a_trailing_page_word_wins_over_a_page_before_the_text() {
    let in_game = |line: &str| {
        Query::of(
            &CommandCall {
                caller: Caller::Operator,
                role: Some(game_api::Role::GameMaster),
                args: line,
            },
            USAGE,
        )
        .expect("a query")
    };
    let q = in_game("page=1 limit=1\ntext=tattoo page=2");
    assert_eq!((q.text.as_str(), q.page, q.limit), ("tattoo", 2, 1));
    // Off the game, a page given keeps the text whole.
    let q = query("page=1\ntext=tattoo page=2");
    assert_eq!((q.text.as_str(), q.page), ("tattoo page=2", 1));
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
