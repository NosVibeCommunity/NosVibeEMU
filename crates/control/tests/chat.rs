//! The chat forms of the `$` line (D171): the generic form, templates, lists, fields, lines, the cut, the fallback.

use crate::support::{answers, block_on, control};
use control::chat::{ChatError, MAX_LINES, WIDTH, lines, utc};
use control::{GameAnswer, Mode, PlayerCaller};
use game_api::{ChatForm, ChatList};
use ids::ChannelId;
use world::{Role, SessionId};

fn ok(form: ChatForm, answer: &str) -> Vec<String> {
    lines(form, answer).unwrap_or_else(|error| panic!("{answer}: {error}"))
}

fn template(text: &'static str, answer: &str) -> Vec<String> {
    ok(ChatForm::Template(text), answer)
}

// --- Generic ---

#[test]
fn generic_reads_an_object_as_key_value_pairs_never_json() {
    assert_eq!(
        ok(
            ChatForm::Generic,
            r#"{"b":2,"a":"x","n":null,"t":true,"inner":{"c":1,"d":{"e":"f"}},"list":[1,"two",null]}"#
        ),
        ["a: x, b: 2, inner.c: 1, inner.d.e: f, list: 1, two, t: true"]
    );
    assert_eq!(ok(ChatForm::Generic, r#"{"none":[]}"#), ["none: none"]);
    // Nothing to show: the command ran.
    assert_eq!(ok(ChatForm::Generic, "{}"), ["Done."]);
    assert_eq!(ok(ChatForm::Generic, "null"), ["Done."]);
    assert_eq!(ok(ChatForm::Generic, "[]"), ["None."]);
    assert_eq!(ok(ChatForm::Generic, "\"a\\nb\""), ["a", "b"]);
    assert_eq!(ok(ChatForm::Generic, "12"), ["12"]);
}

#[test]
fn generic_reads_an_array_as_one_line_per_element_and_nested_arrays_under_a_head() {
    assert_eq!(
        ok(ChatForm::Generic, r#"[{"name":"A","map":1},{"name":"B","map":2},"x"]"#),
        ["map: 1, name: A", "map: 2, name: B", "x"]
    );
    assert_eq!(
        ok(
            ChatForm::Generic,
            r#"{"shard":0,"players":[{"name":"A"},{"name":"B","at":{"x":1}}],"grid":[[1,2]]}"#
        ),
        [
            "shard: 0",
            "grid (1):",
            "- 1, 2",
            "players (2):",
            "- name: A",
            "- at.x: 1, name: B"
        ]
    );
}

#[test]
fn generic_packs_pairs_into_lines_of_the_width_and_breaks_between_pairs() {
    let object: String = (0..30)
        .map(|i| format!("\"key{i:02}\":\"value{i:02}\""))
        .collect::<Vec<_>>()
        .join(",");
    let rendered = ok(ChatForm::Generic, &format!("{{{object}}}"));
    assert!(
        rendered.iter().all(|line| line.chars().count() <= WIDTH),
        "{rendered:?}"
    );
    // Each line ends on a whole pair.
    assert!(rendered.iter().all(|line| line.ends_with(|c: char| c.is_ascii_digit())));
    assert_eq!(
        rendered
            .first()
            .map(|l| l.starts_with("key00: value00, key01: value01")),
        Some(true)
    );
    assert_eq!(rendered.join(", ").matches(": ").count(), 30);
}

// --- Templates ---

#[test]
fn a_template_reads_fields_and_nested_fields() {
    assert_eq!(
        template(
            "{player}'s gold: {gold:n} ({delta:+n}).",
            r#"{"player":"Tester","gold":1000,"delta":500}"#
        ),
        ["Tester's gold: 1,000 (+500)."]
    );
    assert_eq!(
        template(
            "Parcel of {requested.amount} × {requested.name} on its way to {requested.to}.",
            r#"{"requested":{"to":"Bob","amount":2,"name":"Practice Sword","vnum":1}}"#
        ),
        ["Parcel of 2 × Practice Sword on its way to Bob."]
    );
}

#[test]
fn a_template_formats_numbers_lists_booleans_lengths_and_times() {
    let answer = r#"{"big":1234567,"neg":-20,"zero":0,"small":999,"ids":[3,4],"words":["a","b"],"on":true,"off":false,"t":1796738400000000,"name":"Ąę"}"#;
    assert_eq!(
        template("{big:n} {neg:n} {small:n} {zero:n}", answer),
        ["1,234,567 -20 999 0"]
    );
    assert_eq!(template("{big:+n} {neg:+n} {zero:+n}", answer), ["+1,234,567 -20 +0"]);
    assert_eq!(
        template("{ids} / {words:list} / {ids:len} / {name:len}", answer),
        ["3, 4 / a, b / 2 / 2"]
    );
    assert_eq!(
        template("{on:onoff} {off:onoff} {on:yesno} {off:yesno} {on}", answer),
        ["on off yes no true"]
    );
    assert_eq!(template("until {t:utc}", answer), ["until 2026-12-08 14:00 UTC"]);
}

#[test]
fn utc_is_a_fixed_civil_date() {
    assert_eq!(utc(0), "1970-01-01 00:00 UTC");
    assert_eq!(utc(59_999_999), "1970-01-01 00:00 UTC");
    assert_eq!(utc(-1), "1969-12-31 23:59 UTC");
    // A leap day, and the turn of a century that is not a leap year.
    assert_eq!(utc(951_782_400_000_000), "2000-02-29 00:00 UTC");
    assert_eq!(utc(4_107_542_400_000_000), "2100-03-01 00:00 UTC");
}

#[test]
fn an_optional_segment_drops_when_a_field_in_it_is_missing_or_null() {
    const T: &str = "Teleported {player} to map {map} ({x}, {y})[ on channel {channel}].";
    assert_eq!(
        template(T, r#"{"player":"A","map":1,"x":2,"y":3,"channel":2}"#),
        ["Teleported A to map 1 (2, 3) on channel 2."]
    );
    assert_eq!(
        template(T, r#"{"player":"A","map":1,"x":2,"y":3}"#),
        ["Teleported A to map 1 (2, 3)."]
    );
    assert_eq!(
        template(T, r#"{"player":"A","map":1,"x":2,"y":3,"channel":null}"#),
        ["Teleported A to map 1 (2, 3)."]
    );
    assert_eq!(
        template(
            "Created {amount} × {name}[ +{upgrade}][ r{rarity}].",
            r#"{"amount":1,"name":"Sword","rarity":3}"#
        ),
        ["Created 1 × Sword r3."]
    );
}

#[test]
fn doubled_brackets_are_literal_and_a_newline_starts_a_line() {
    assert_eq!(
        template("[[{vnum}]] {name} {{x}}", r#"{"vnum":1,"name":"Sword"}"#),
        ["[1] Sword {x}"]
    );
    assert_eq!(template("one {a}\n[{b}]\nthree", r#"{"a":1}"#), ["one 1", "three"]);
}

#[test]
fn over_an_array_a_template_reads_count_and_sums() {
    assert_eq!(
        template(
            "Shout sent to {sum.reached:n} players on {count} shards.",
            r#"[{"reached":1200},{"reached":34}]"#
        ),
        ["Shout sent to 1,234 players on 2 shards."]
    );
    assert_eq!(template("{count} {sum.reached}", "[]"), ["0 0"]);
}

#[test]
fn a_template_that_does_not_fit_is_an_error() {
    assert_eq!(
        lines(ChatForm::Template("{player} {gold}"), r#"{"player":"A"}"#),
        Err(ChatError::Missing("gold".into()))
    );
    assert_eq!(
        lines(ChatForm::Template("{player:n}"), r#"{"player":"A"}"#),
        Err(ChatError::Format("player:n".into()))
    );
    assert_eq!(
        lines(ChatForm::Template("{a:what}"), r#"{"a":1}"#),
        Err(ChatError::Format("a:what".into()))
    );
    for broken in ["{a", "a}", "[a", "a]", "[[a] [b]]", "[a [b]]"] {
        assert!(
            matches!(
                lines(ChatForm::Template(broken), r#"{"a":1}"#),
                Err(ChatError::Template(_))
            ),
            "{broken}"
        );
    }
    assert_eq!(lines(ChatForm::Template("{a}"), "not json"), Err(ChatError::NotJson));
}

// --- Lists ---

const ONLINE: ChatForm =
    ChatForm::List(ChatList::new("{name} lv {level}, ch {channel}", "Nobody online.").head("{count} online:"));

const SEARCH: ChatForm = ChatForm::List(
    ChatList::new("[[{vnum}]] {name}", "No match.")
        .of("matches")
        .head("{count} matches for \"{text}\":")
        .foot("[... page={next_page} for more]"),
);

#[test]
fn a_list_reads_a_head_and_one_line_per_element() {
    assert_eq!(
        ok(
            ONLINE,
            r#"[{"name":"A","level":10,"channel":1},{"name":"B","level":99,"channel":2}]"#
        ),
        ["2 online:", "A lv 10, ch 1", "B lv 99, ch 2"]
    );
    assert_eq!(ok(ONLINE, "[]"), ["0 online:", "Nobody online."]);
}

#[test]
fn a_list_in_an_object_reads_its_fields_and_a_foot_that_drops_without_its_field() {
    let page = r#"{"text":"sword","count":3,"matches":[{"vnum":1,"name":"Sword"},{"vnum":2,"name":"Long Sword"}],"next_page":2}"#;
    assert_eq!(
        ok(SEARCH, page),
        [
            "3 matches for \"sword\":",
            "[1] Sword",
            "[2] Long Sword",
            "... page=2 for more"
        ]
    );
    let last = r#"{"text":"sword","count":2,"matches":[{"vnum":1,"name":"Sword"}],"next_page":null}"#;
    assert_eq!(ok(SEARCH, last), ["2 matches for \"sword\":", "[1] Sword"]);
    let none = r#"{"text":"x","count":0,"matches":[],"next_page":null}"#;
    assert_eq!(ok(SEARCH, none), ["0 matches for \"x\":", "No match."]);
    assert_eq!(
        lines(SEARCH, r#"{"text":"x"}"#),
        Err(ChatError::Missing("matches".into()))
    );
    assert_eq!(lines(ONLINE, "{}"), Err(ChatError::Shape));
}

#[test]
fn a_long_list_is_cut_at_twenty_lines_and_keeps_its_foot() {
    let items: Vec<String> = (0..40).map(|i| format!("{{\"vnum\":{i},\"name\":\"N{i}\"}}")).collect();
    let answer = format!(
        r#"{{"text":"n","count":40,"matches":[{}],"next_page":2}}"#,
        items.join(",")
    );
    let rendered = ok(SEARCH, &answer);
    assert_eq!(rendered.len(), MAX_LINES);
    assert_eq!(rendered[0], "40 matches for \"n\":");
    assert_eq!(rendered[17], "[16] N16");
    // 41 lines of body (the head and 40 items) in 19 places: 18 kept, the notice, then the foot.
    assert_eq!(rendered[18], "... (23 more lines)");
    assert_eq!(rendered[19], "... page=2 for more");
    let rendered = ok(
        ONLINE,
        &format!(
            "[{}]",
            (0..30)
                .map(|i| format!(r#"{{"name":"P{i}","level":1,"channel":1}}"#))
                .collect::<Vec<_>>()
                .join(",")
        ),
    );
    assert_eq!(rendered.len(), MAX_LINES);
    assert_eq!(rendered[19], "... (12 more lines)");
}

// --- Fields and lines ---

#[test]
fn a_field_reads_the_handlers_text() {
    let form = ChatForm::Field("text");
    assert_eq!(
        ok(form, r#"{"text":"Learned Cleave (240).","skill":240}"#),
        ["Learned Cleave (240)."]
    );
    assert_eq!(ok(form, r#"{"text":"one\ntwo"}"#), ["one", "two"]);
    assert_eq!(ok(form, r#"{"text":["one","two"]}"#), ["one", "two"]);
    // An answer that is lines reads as lines (`combat.trace`'s hit).
    assert_eq!(ok(form, r#"["a","b"]"#), ["a", "b"]);
    // An empty text is no line: the system's own packets answered (`$fl`, `$bl`, `$pinv`).
    assert!(ok(form, r#"{"found":true,"text":""}"#).is_empty());
    assert!(ok(form, r#"{"text":[]}"#).is_empty());
    assert_eq!(lines(form, r#"{"skill":240}"#), Err(ChatError::Missing("text".into())));
    assert_eq!(lines(form, r#"{"text":5}"#), Err(ChatError::Shape));
}

#[test]
fn lines_are_the_handlers_lines_with_their_own_notice() {
    assert_eq!(ok(ChatForm::Lines, r#"["a","b"]"#), ["a", "b"]);
    let many: Vec<String> = (0..25)
        .map(|i| format!("\"l{i}\""))
        .chain(["\"...\"".to_owned()])
        .collect();
    let rendered = ok(ChatForm::Lines, &format!("[{}]", many.join(",")));
    assert_eq!(rendered.len(), MAX_LINES);
    assert_eq!(rendered[19], "...");
    assert_eq!(lines(ChatForm::Lines, r#"{"a":1}"#), Err(ChatError::Shape));
}

// --- The cut ---

#[test]
fn a_long_line_wraps_at_a_space_within_the_width_else_is_cut() {
    let words = "word ".repeat(40);
    let rendered = template("{t}", &format!(r#"{{"t":"{words}"}}"#));
    assert_eq!(rendered.len(), 2);
    assert_eq!(rendered[0].chars().count(), 119);
    assert!(
        rendered
            .iter()
            .all(|line| !line.starts_with(' ') && !line.ends_with(' '))
    );
    let solid = "x".repeat(130);
    assert_eq!(
        template("{t}", &format!(r#"{{"t":"{solid}"}}"#)),
        ["x".repeat(WIDTH), "x".repeat(10)]
    );
    // Characters, not bytes.
    let wide = "ą".repeat(121);
    assert_eq!(
        template("{t}", &format!(r#"{{"t":"{wide}"}}"#)),
        ["ą".repeat(WIDTH), "ą".to_owned()]
    );
}

/// Council R1-5: a character of more than one byte just past the width (`×`, two bytes) made the search for a space
/// read no head at all, so the line was cut inside a word instead of at its last space.
#[test]
fn a_wide_character_just_past_the_width_still_wraps_at_the_last_space() {
    let head = "a".repeat(WIDTH - 3);
    let text = format!("{head} 22×5");
    assert_eq!(text.chars().nth(WIDTH).unwrap(), '×');
    assert_eq!(
        template("{t}", &format!(r#"{{"t":"{text}"}}"#)),
        [head, "22×5".to_owned()]
    );
    // A space just past the width cuts there.
    let exact = format!("{} ×", "b".repeat(WIDTH));
    assert_eq!(
        template("{t}", &format!(r#"{{"t":"{exact}"}}"#)),
        ["b".repeat(WIDTH), "×".to_owned()]
    );
}

// --- The `$` line ---

fn gm() -> PlayerCaller {
    PlayerCaller {
        session: SessionId::new(7),
        channel: ChannelId::new(2),
        role: Role::GameMaster,
        name: "Gm".into(),
        line: 1,
    }
}

#[test]
fn a_game_line_reads_in_the_commands_form_and_falls_back_to_the_generic_one() {
    // The fake world's `player.teleport` reads "Teleported {player} to map {map} ({x}, {y})."
    let (front, _) = control(
        Mode::Production,
        vec![answers(Ok(Ok(r#"{"player":"Gm","map":1,"x":4,"y":3}"#.into())))],
    );
    assert_eq!(
        block_on(front.game_line(gm(), "$teleport 1 4 3")),
        GameAnswer::Done(vec!["Teleported Gm to map 1 (4, 3).".into()])
    );
    // A field missing: the generic form, not an error.
    let (front, _) = control(
        Mode::Production,
        vec![answers(Ok(Ok(r#"{"map":1,"moved":true}"#.into())))],
    );
    assert_eq!(
        block_on(front.game_line(gm(), "$teleport 1")),
        GameAnswer::Done(vec!["map: 1, moved: true".into()])
    );
}
