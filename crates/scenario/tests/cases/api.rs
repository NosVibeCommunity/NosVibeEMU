//! The API's rules on small scripts in the simulator (`docs/spec/toolkit/scenarios.md` §2).

use crate::support::{fails_with, simulate};

#[test]
fn an_entry_reads_its_whole_map_join_and_leaves_nothing_unread() {
    simulate(
        r#"
        local ada = quick_login("ada")
        -- The map join, whole: from `c_info` to the town's NPC (`in 2`) and its shop's sign, its last packet here.
        assert_eq(ada.join[1].header, "c_info")
        assert_eq(ada.join[#ada.join].header, "shop")
        assert_eq(ada.join[#ada.join - 1].header, "in")
        assert_eq(ada.join[#ada.join - 1].kind, 2)
        assert_eq(ada.join[#ada.join - 1].vnum, 2)
        assert_eq(find(ada.join, "at").x, 12)
        assert_eq(#ada:received(), 0, "nothing unread")
        -- Bo's join holds Ada's `in`; Ada gets Bo's, unread.
        local bo = quick_login("bo")
        assert_eq(find(bo.join, "in").name, "Ada")
        assert_eq(ada:expect("in").name, "Bo")
        "#,
    )
    .unwrap();
    fails_with(
        r#"
        local ada = quick_login("ada")
        find(ada.join, "mv")
        "#,
        "find: no `mv` among c_info, c_mode",
    );
}

#[test]
fn expect_reads_up_to_its_packet_and_the_rest_stays_unread() {
    simulate(
        r#"
        local ada = quick_login("ada", { map = 3, x = 1, y = 2 })
        local bo = quick_login("bo", { map = 3, x = 30, y = 3 })
        bo:send("walk 31 3 0 14")
        bo:send("rest 1 1 " .. bo.id)
        -- Ada got Bo's `in`, `mv`, `rest`: `expect` reads up to the `mv`, the `rest` stays.
        assert_eq(ada:expect("mv").id, bo.id)
        local rest = ada:received()
        assert_eq(#rest, 1)
        assert_eq(rest[1].header, "rest")
        assert_eq(#ada:received(), 0, "received reads everything")
        "#,
    )
    .unwrap();
}

#[test]
fn expect_next_reads_the_next_packet_only_when_it_has_the_header() {
    simulate(
        r#"
        local ada = quick_login("ada", { map = 3, x = 1, y = 2 })
        ada:send("walk 5 2 0 14")
        assert_eq(ada:expect_next("cond").id, ada.id)
        "#,
    )
    .unwrap();
    fails_with(
        r#"
        local ada = quick_login("ada", { map = 3, x = 1, y = 2 })
        ada:send("walk 30 2 0 14")
        ada:expect_next("tp")
        "#,
        "the next packet is not `tp`: cond",
    );
}

#[test]
fn expect_join_reads_a_map_change_whole() {
    simulate(
        r#"
        local ada = quick_login("ada")
        world.teleport("Ada", 2, 3, 3)
        local join = ada:expect_join()
        assert_eq(join[1].header, "c_info", "from its first packet")
        assert_eq(find(join, "at").map, 2)
        assert_eq(#ada:received(), 0, "the leave before it and the join are read")
        "#,
    )
    .unwrap();
    fails_with(
        r#"
        local ada = quick_login("ada")
        ada:expect_join()
        "#,
        "no `c_info` packet",
    );
}

#[test]
fn follow_fails_without_a_channel_move() {
    fails_with(
        r#"
        local ada = quick_login("ada")
        ada:follow()
        "#,
        "the world sent Ada no channel move (`mz`) to follow",
    );
    // A move refused by the host (no shard owns channel 9) sends nothing to follow either.
    fails_with(
        r#"
        setup({ channels = 2 })
        local ada = quick_login("ada")
        world.command("channel.move", { channel = 9, player = "Ada" })
        ada:follow()
        "#,
        "no channel move",
    );
}

#[test]
fn expect_fails_naming_what_is_unread() {
    fails_with(
        r#"
        local ada = quick_login("ada", { map = 3, x = 1, y = 2 })
        local bo = quick_login("bo", { map = 3, x = 30, y = 3 })
        bo:send("walk 31 3 0 14")
        ada:expect("out")
        "#,
        "no `out` packet; unread: in mv",
    );
}

#[test]
fn expect_none_fails_on_a_packet_that_came_and_reads_nothing() {
    simulate(
        r#"
        local ada = quick_login("ada")
        local bo = quick_login("bo")
        ada:expect_none("mv")
        ada:expect_none("out")
        assert_eq(ada:expect("in").name, "Bo", "nothing was read")
        "#,
    )
    .unwrap();
    fails_with(
        r#"
        local ada = quick_login("ada")
        local bo = quick_login("bo")
        ada:expect_none("in")
        "#,
        "a packet came that should not: in 1 Bo",
    );
}

#[test]
fn a_packet_is_read_by_its_shape_and_its_words() {
    simulate(
        r#"
        local ada = quick_login("ada")
        local at = find(ada.join, "at")
        assert_eq(at.header, "at")
        assert_eq(at.words[2], "1", "words come after the header")
        assert_eq(at.line, "at " .. table.concat(at.words, " "))
        assert_eq({ at.character, at.map, at.x, at.y, at.music }, { ada.id, 1, 12, 6, 1 })
        -- A header without a shape has its words only.
        local sc = find(ada.join, "sc")
        assert_eq(sc.words[1], "0")
        assert_eq(sc.character, nil)
        "#,
    )
    .unwrap();
}

#[test]
fn setup_lays_out_the_world_before_anything_else() {
    simulate(
        r#"
        setup({ channels = 2, seed = 9 })
        local ada = quick_login("ada", { channel = 2 })
        assert_eq(ada.channel, 2)
        local bo = quick_login("bo")
        -- Another channel is another world: they do not see each other.
        bo:expect_none("in")
        assert_eq(world.players()[1].channel, 1, "players come in shard order")
        "#,
    )
    .unwrap();
    fails_with(
        r#"
        quick_login("ada")
        setup({ channels = 2 })
        "#,
        "setup comes before anything else",
    );
    fails_with(r#"setup({ channels = 9 })"#, "`channels` must be 1 to 8");
}

#[test]
fn quick_login_places_the_character_and_login_plays_it_as_stored() {
    simulate(
        r#"
        local ada = quick_login("ada", { map = 2, x = 3, y = 3 })
        local at = find(ada.join, "at")
        assert_eq({ at.map, at.x, at.y }, { 2, 3, 3 })
        ada:leave()
        local again = login("ada")
        assert_eq(find(again.join, "at").map, 2, "the stored place")
        again:leave()
        -- Applying the fixture again replaces the character: a new one, on the fixture's place.
        local fresh = quick_login("ada")
        assert_eq(fresh.id == ada.id, false, "a new character")
        assert_eq(find(fresh.join, "at").map, 1)
        "#,
    )
    .unwrap();
    fails_with(
        r#"quick_login("ada", { map = 1, x = 0, y = 0 })"#,
        "a character's cell is not walkable",
    );
    fails_with(
        r#"quick_login("ada", { map = 1, x = 3 })"#,
        "needs map, x and y together",
    );
    fails_with(r#"login("ada")"#, "no account scn_ada");
}

#[test]
fn a_fixture_is_refused_while_its_account_plays_and_twice_it_is_one_session() {
    fails_with(
        r#"
        quick_login("ada")
        quick_login("ada")
        "#,
        "a character of the account is in the world: leave first",
    );
    fails_with(
        r#"
        local ada = quick_login("ada")
        ada:leave()
        ada:leave()
        "#,
        "Ada already left",
    );
}

#[test]
fn commands_answer_json_and_host_commands_are_not_in_the_simulator() {
    simulate(
        r#"
        quick_login("ada")
        local listed = world.command("players_list")
        assert_eq(listed[1].name, "Ada", "a command by its tool name")
        local maps = world.command("maps.list", { map = 1 })
        assert_eq(maps[1].players, 1)
        assert_eq(world.player("ada").name, "Ada", "names without case")
        "#,
    )
    .unwrap();
    fails_with(r#"world.command("time.freeze")"#, "the host's commands run live only");
    fails_with(r#"world.command("no.such")"#, "no command `no.such` in the simulator");
    fails_with(r#"world.player("Nobody")"#, "player.inspect: player not found");
    fails_with(r#"world.teleport("Nobody", 1, 3)"#, "x and y go together");
    fails_with(r#"world.teleport("Nobody")"#, "a map, a cell, or both");
}

#[test]
fn time_moves_only_when_the_script_says() {
    simulate(
        r#"
        assert_eq(time.now(), 0)
        quick_login("ada")
        assert_eq(time.now(), 0, "nothing else moves it")
        assert_eq(time.advance(1500), 1500)
        assert_eq(time.now(), 1500)
        "#,
    )
    .unwrap();
}

/// A step longer than the live server takes fails in both modes with the same error, before the world moves.
#[test]
fn a_time_step_over_a_day_fails_the_same_in_both_modes() {
    let limit = runtime::MAX_ADVANCE_MS;
    let over = format!("time.advance({})", limit + 1);
    let expected = format!("`ms` is at most {limit}");
    simulate(&format!("assert_eq(time.advance({limit}), {limit})")).unwrap();
    fails_with(&over, &expected);
    let live = scenario::runner::run_script(
        "over",
        &over,
        &crate::support::root().join("scenarios/fixtures"),
        Box::new(QuietWorld),
    );
    let error = live.unwrap_err();
    assert!(error.contains(&expected), "{error}");
    // The document says so, with the server's own number.
    let summary = scenario::api::FUNCTIONS
        .iter()
        .find(|function| function.name == "time.advance")
        .map(|function| function.summary)
        .unwrap_or_default();
    assert!(summary.contains(&format!("at most {limit}")), "{summary}");
}

#[test]
fn assert_eq_compares_tables_by_content_and_says_what_differs() {
    simulate(r#"assert_eq({ 1, "a", { b = true } }, { 1, "a", { b = true } })"#).unwrap();
    fails_with(
        r#"assert_eq({ 1, 2 }, { 1, 3 }, "pair")"#,
        "pair: expected [1,3], got [1,2]",
    );
    fails_with(r#"assert_eq({ a = 1 }, { a = 1, b = 2 })"#, r#"expected {"a":1,"b":2}"#);
    fails_with(r#"assert_eq("x", 1)"#, r#"expected 1, got "x""#);
}

#[test]
fn a_script_has_no_clock_and_draws_the_same_numbers_each_run() {
    simulate(
        r#"
        assert_eq(os, nil, "no os library: no wall clock")
        assert_eq(debug, nil)
        assert_eq(require, nil, "no files read")
        assert_eq(loadstring, nil, "no code compiled at run time")
        assert_eq(collectgarbage, nil, "no memory read")
        assert_eq(gcinfo, nil, "no memory read")
        assert_eq(typeof(pcall), "function", "the base functions stay")
        "#,
    )
    .unwrap();
    // The seed is fixed: the first draw is the one of a VM seeded with 1.
    let draw = r#"assert_eq(math.random(1, 1000000), DRAW)"#;
    let value = {
        let lua = mlua::Lua::new();
        lua.load("math.randomseed(1) return math.random(1, 1000000)")
            .eval::<i64>()
            .unwrap()
    };
    simulate(&draw.replace("DRAW", &value.to_string())).unwrap();
}

#[test]
fn the_simulator_s_transcript_is_what_clients_sent_and_received() {
    let transcript = simulate(
        r#"
        local ada = quick_login("ada")
        ada:send("walk 13 6 1 14")
        ada:leave()
        "#,
    )
    .unwrap();
    let lines: Vec<&str> = transcript.lines().collect();
    // The world entry's skill list (the combat system) and pockets (the inventory system), then the map join.
    assert_eq!(lines[0], "[    0.000] #1 < ski 0 200 201");
    assert_eq!(lines[1], "[    0.000] #1 < exts 0 48 48 48 0");
    assert!(
        lines.contains(&"[    0.000] #1 < c_info Ada - -1 -1 - 1 0 0 0 0 0 0 0 0 0 0 0 0 0"),
        "{transcript}"
    );
    assert!(lines.contains(&"[    0.000] #1 > walk 13 6 1 14"), "{transcript}");
    assert_eq!(lines.last(), Some(&"[    0.000] #1 x client left"));
}

/// A world whose packets never come and whose clients wait as long as they are let (a live server that went quiet):
/// what the run's deadline cuts.
struct QuietWorld;

impl scenario::backend::Backend for QuietWorld {
    fn mode(&self) -> scenario::backend::Mode {
        scenario::backend::Mode::Live
    }
    fn setup(&mut self, _: scenario::backend::Setup) -> Result<(), scenario::error::Error> {
        Ok(())
    }
    fn apply(&mut self, _: &scenario::fixture::Fixture) -> Result<scenario::backend::Applied, scenario::error::Error> {
        Ok(scenario::backend::Applied { account: 1 })
    }
    fn enter(
        &mut self,
        _: &scenario::fixture::Fixture,
        _: u8,
        _: u8,
    ) -> Result<scenario::backend::Entered, scenario::error::Error> {
        Ok(scenario::backend::Entered {
            client: 0,
            account: 1,
            character: 1,
            name: "Ada".into(),
            received: Vec::new(),
        })
    }
    fn send(&mut self, _: usize, _: &str) -> Result<(), scenario::error::Error> {
        Ok(())
    }
    fn receive(
        &mut self,
        _: usize,
        deadline: std::time::Instant,
        _: &mut std::collections::VecDeque<String>,
    ) -> Result<bool, scenario::error::Error> {
        std::thread::sleep(deadline.saturating_duration_since(std::time::Instant::now()));
        Ok(false)
    }
    fn is_closed(&self, _: usize) -> bool {
        false
    }
    fn leave(&mut self, _: usize) -> Result<(), scenario::error::Error> {
        Ok(())
    }
    fn follow(&mut self, _: usize) -> Result<(scenario::backend::Entered, u8), scenario::error::Error> {
        Err(scenario::error::Error::NoMove(String::new()))
    }
    fn command(
        &mut self,
        _: &str,
        _: serde_json::Map<String, serde_json::Value>,
    ) -> Result<serde_json::Value, scenario::error::Error> {
        Ok(serde_json::Value::Null)
    }
    fn advance(&mut self, _: u64) -> Result<u64, scenario::error::Error> {
        Ok(0)
    }
    fn now(&mut self) -> Result<u64, scenario::error::Error> {
        Ok(0)
    }
    fn finish(&mut self) -> Result<Option<String>, scenario::error::Error> {
        Ok(None)
    }
}

/// A wait longer than the run's limit is cut at the limit: the VM's interrupt cannot run inside a wait, so the wait
/// itself must end there.
#[test]
fn a_long_wait_ends_at_the_run_s_deadline() {
    let limit = std::time::Duration::from_millis(500);
    for wait in [
        r#"quick_login("ada"):expect("never", { within_ms = 600000 })"#,
        r#"quick_login("ada"):expect_none("never", { within_ms = 600000 })"#,
    ] {
        let started = std::time::Instant::now();
        let ran = scenario::runner::run_script_within(
            "deadline",
            wait,
            &crate::support::root().join("scenarios/fixtures"),
            Box::new(QuietWorld),
            limit,
        );
        let error = ran.unwrap_err();
        assert!(error.contains("wall-clock limit"), "{error}");
        assert!(
            started.elapsed() < std::time::Duration::from_secs(10),
            "{:?}",
            started.elapsed()
        );
    }
}

/// A script's tables that share children are bounded where native code walks them: a command's arguments and
/// `assert_eq` stop at the limits with a clear error, and the same table is equal to itself without being expanded
/// (council K6).
#[test]
fn shared_tables_are_bounded_in_arguments_and_comparisons() {
    const GRAPH: &str = "local function graph() local t = {} local c = t \
        for i = 1, 30 do local n = {} c.a = n c.b = n c = n end return t end";
    fails_with(
        &format!("{GRAPH}\nworld.command('players.list', {{ filter = graph() }})"),
        "more than 100000 values",
    );
    fails_with(
        &format!("{GRAPH}\nassert_eq(graph(), graph())"),
        "assert_eq: more than 100000 values",
    );
    simulate(&format!("{GRAPH}\nlocal g = graph() assert_eq(g, g)")).unwrap();
    fails_with(
        "local t = {} t.self = t assert_eq(t, { self = {} })",
        "assert_eq: a table holds itself",
    );
    // One large string under many paths (council P3B, U7): each copy is charged before it is made.
    fails_with(
        "local big = string.rep('x', 1024 * 1024) local files = {} \
         for i = 1, 64 do files['maps/m' .. i .. '.toml'] = big end content.edit(files)",
        "content files: more than",
    );
}
