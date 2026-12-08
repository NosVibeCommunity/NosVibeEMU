//! The configuration file.

use ids::ChannelId;
use lobby::LobbyConfig;
use runtime::ClockMode;
use server::config::{Config, ConfigError, MAX_INBOUND_BYTES};
use std::net::Ipv4Addr;
use std::path::Path;
use std::time::Duration;

const DEV: &str = include_str!("../../dev.toml");
const DEV_SYNTHETIC: &str = include_str!("../../dev-synthetic.toml");

const SMALLEST: &str = r#"
[server]
name = "Small"

[login]
bind = "0.0.0.0:4000"

[database]
url = "postgres:///nosvibe"
"#;

#[test]
fn the_development_file_parses() {
    let config = Config::parse(DEV).unwrap();
    assert_eq!(config.channels.len(), 2);
    let lobby = config.lobby();
    assert_eq!(lobby.server_name, "NosVibe Dev");
    assert_eq!(lobby.channels[1].public_address, Ipv4Addr::LOCALHOST);
    assert_eq!(lobby.client_version, None);
}

#[test]
fn absent_sections_take_the_lobbys_defaults() {
    let config = Config::parse(SMALLEST).unwrap();
    assert!(config.channels.is_empty());
    let lobby = config.lobby();
    let defaults = LobbyConfig::new(lobby.login, "Small", Vec::new());
    assert_eq!(lobby.timeouts, defaults.timeouts);
    assert_eq!(lobby.limits, defaults.limits);
    assert_eq!(lobby.session_key_lifetime, defaults.session_key_lifetime);
    assert_eq!(lobby.creation_cooldown, Duration::from_secs(20 * 60));
    assert_eq!(config.log_level(), tracing::Level::INFO);
    assert_eq!(config.shutdown_grace(), Duration::from_secs(10));
}

#[test]
fn values_reach_the_lobby() {
    let text = format!(
        "{SMALLEST}\n[timeouts]\nidle_seconds = 5\n[limits]\nlogin_attempt_burst = 3\n[characters]\nforbidden_names = [\"AdMin\"]\n"
    );
    let lobby = Config::parse(&text).unwrap().lobby();
    assert_eq!(lobby.timeouts.idle, Duration::from_secs(5));
    assert_eq!(lobby.limits.login_attempts.burst, 3);
    // Words are compared with the lower-cased name.
    assert_eq!(lobby.forbidden_names, ["admin"]);
}

#[test]
fn mistakes_are_refused() {
    let unknown = format!("{SMALLEST}\n[limits]\nlogin_burst = 3\n");
    assert!(matches!(Config::parse(&unknown), Err(ConfigError::Syntax(_))));
    let level = SMALLEST.replace("name = \"Small\"", "name = \"Small\"\nlog = \"loud\"");
    assert!(matches!(Config::parse(&level), Err(ConfigError::Invalid(_))));
    let name = SMALLEST.replace("Small", "a:b");
    assert!(matches!(Config::parse(&name), Err(ConfigError::Invalid(_))));
    let channel = "\n[[channels]]\nid = 1\nbind = \"0.0.0.0:4001\"\npublic_address = \"127.0.0.1\"\n";
    let twice = format!("{SMALLEST}{channel}{channel}");
    assert!(matches!(Config::parse(&twice), Err(ConfigError::Invalid(_))));
    let zero = format!("{SMALLEST}{}", channel.replace("id = 1", "id = 0"));
    assert!(matches!(Config::parse(&zero), Err(ConfigError::Invalid(_))));
}

#[test]
fn a_server_name_with_a_control_character_is_refused() {
    // A line end would split the `NsTeST` frame (`\n` ends a login packet).
    for name in ["a\\nb", "a\\tb", "a\\u0000b", "a\\u007fb"] {
        let text = SMALLEST.replace("\"Small\"", &format!("\"{name}\""));
        assert!(matches!(Config::parse(&text), Err(ConfigError::Invalid(_))), "{name}");
    }
    let spaced = SMALLEST.replace("\"Small\"", "\"Small Server\"");
    assert!(Config::parse(&spaced).is_ok());
}

#[test]
fn timeouts_are_one_second_to_one_day() {
    for key in [
        "login_seconds",
        "handshake_seconds",
        "idle_seconds",
        "session_key_seconds",
        "shutdown_seconds",
        "leave_seconds",
    ] {
        for (value, ok) in [
            (0, false),
            (1, true),
            (86_400, true),
            (86_401, false),
            (u64::MAX / 2, false),
        ] {
            let text = format!("{SMALLEST}\n[timeouts]\n{key} = {value}\n");
            assert_eq!(Config::parse(&text).is_ok(), ok, "{key} = {value}");
        }
    }
}

/// `SMALLEST` with `channels` channels and the server name `name`.
fn with_channels(name: &str, channels: u8) -> String {
    let mut text = SMALLEST.replace("\"Small\"", &format!("\"{name}\""));
    for id in 1..=channels {
        text.push_str(&format!(
            "\n[[channels]]\nid = {id}\nbind = \"0.0.0.0:{}\"\npublic_address = \"255.255.255.255\"\n",
            4000 + u16::from(id)
        ));
    }
    text
}

#[test]
fn a_server_list_the_client_cannot_take_is_refused() {
    // The name is repeated for every channel: 40 channels of a 250-character name are about 11 KiB, more than the
    // client's 8 KiB receive buffer; every login would end without an answer.
    let long = "N".repeat(250);
    let refused = Config::parse(&with_channels(&long, 40));
    assert!(
        matches!(&refused, Err(ConfigError::Invalid(m)) if m.contains("server list")),
        "{refused:?}"
    );
    assert!(Config::parse(&with_channels(&long, 4)).is_ok());
    assert!(Config::parse(&with_channels("Short", 40)).is_ok());
}

#[test]
fn the_server_list_bound_is_exact() {
    // With one channel, the longest name that fits takes the list to the client's 8 KiB exactly.
    let config = Config::parse(&with_channels("N", 1)).unwrap();
    let one = lobby::largest_server_list(&config.lobby());
    let fits = "N".repeat(1 + lobby::CLIENT_RECEIVE_BUFFER - one);
    let config = Config::parse(&with_channels(&fits, 1)).unwrap();
    assert_eq!(
        lobby::largest_server_list(&config.lobby()),
        lobby::CLIENT_RECEIVE_BUFFER
    );
    assert!(Config::parse(&with_channels(&format!("{fits}N"), 1)).is_err());
}

#[test]
fn a_database_pool_needs_a_connection() {
    let zero = SMALLEST.replace("postgres:///nosvibe\"", "postgres:///nosvibe\"\nmax_connections = 0");
    let refused = Config::parse(&zero);
    assert!(
        matches!(&refused, Err(ConfigError::Invalid(m)) if m.contains("max_connections")),
        "{refused:?}"
    );
    let one = SMALLEST.replace("postgres:///nosvibe\"", "postgres:///nosvibe\"\nmax_connections = 1");
    assert_eq!(Config::parse(&one).unwrap().database.max_connections, 1);
}

/// The lobby settings of Phase 2 have keys (sessions.md §8): `timeouts.leave_seconds` and `limits.inbound_bytes`.
#[test]
fn the_leave_wait_and_the_inbound_limit_reach_the_lobby() {
    let defaults = Config::parse(SMALLEST).unwrap().lobby();
    assert_eq!(defaults.timeouts.leave, Duration::from_secs(30));
    assert_eq!(defaults.limits.inbound, 32 * 1024);
    let text = format!("{SMALLEST}\n[timeouts]\nleave_seconds = 45\n[limits]\ninbound_bytes = 65536\n");
    let lobby = Config::parse(&text).unwrap().lobby();
    assert_eq!(lobby.timeouts.leave, Duration::from_secs(45));
    assert_eq!(lobby.limits.inbound, 65_536);
}

/// The inbound queue must hold one longest packet as the queue counts it (its decoded UTF-8 text plus a 4-byte cost),
/// and no more than 1 MiB.
#[test]
fn the_inbound_limit_holds_one_longest_packet() {
    let smallest = 3 * proto::channel::DEFAULT_LIMIT + lobby::LINE_COST;
    for (bytes, ok) in [
        (0, false),
        (proto::channel::DEFAULT_LIMIT + lobby::LINE_COST, false),
        (smallest - 1, false),
        (smallest, true),
        (MAX_INBOUND_BYTES, true),
        (MAX_INBOUND_BYTES + 1, false),
    ] {
        let text = format!("{SMALLEST}\n[limits]\ninbound_bytes = {bytes}\n");
        let parsed = Config::parse(&text);
        assert_eq!(parsed.is_ok(), ok, "inbound_bytes = {bytes}: {parsed:?}");
    }
}

/// Why three bytes per frame byte: a packet of upper-half codepage characters (`€` is byte 0x80 in Windows-1252 and
/// three bytes in UTF-8) fits the 8 KiB frame packed, and decodes to almost three times as many bytes of text.
#[test]
fn the_longest_packet_decodes_to_almost_three_times_its_frame() {
    let codepage_text = vec![0x80_u8; 8_000];
    let mut packed = Vec::new();
    proto::channel::pack::pack_client(&codepage_text, &mut packed);
    assert!(packed.len() < proto::channel::DEFAULT_LIMIT, "{}", packed.len());
    let mut line = String::new();
    proto::Codepage::Windows1252.decode_into(&codepage_text, &mut line);
    let cost = line.len() + lobby::LINE_COST;
    assert!(
        cost > proto::channel::DEFAULT_LIMIT + lobby::LINE_COST,
        "the frame-sized budget would refuse it"
    );
    assert!(cost <= 3 * proto::channel::DEFAULT_LIMIT + lobby::LINE_COST);
}

#[test]
fn the_world_section_reaches_the_runtime() {
    let config = Config::parse(&with_channels("W", 3)).unwrap();
    // Absent: one shard per channel up to two, the seed given, the real clock.
    let runtime = config.runtime(42);
    assert_eq!(runtime.channels, [1, 2, 3].map(ChannelId::new));
    assert_eq!((runtime.shards, runtime.seed, runtime.clock), (2, 42, ClockMode::Real));
    assert_eq!(
        config.content_path(Path::new("/srv/nosvibe")),
        Path::new("/srv/nosvibe/content")
    );

    // The manual clock is refused in production (owner, 2026-12-04), the default mode, and taken in development.
    let world = "\n[world]\ncontent = \"/data/content\"\nshards = 3\nseed = 7\nclock = \"manual\"\n";
    let production = format!("{}{world}", with_channels("W", 3));
    assert!(
        matches!(Config::parse(&production), Err(ConfigError::Invalid(message)) if message.contains("world.clock")),
        "the manual clock in production"
    );
    let text = format!(
        "{}{world}",
        with_channels("W", 3).replace("[server]\n", "[server]\nmode = \"development\"\n")
    );
    let config = Config::parse(&text).unwrap();
    let runtime = config.runtime(42);
    assert_eq!((runtime.shards, runtime.seed, runtime.clock), (3, 7, ClockMode::Manual));
    // An absolute path is kept as it is.
    assert_eq!(
        config.content_path(Path::new("/srv/nosvibe")),
        Path::new("/data/content")
    );
}

/// `[content]` (`docs/spec/world/saves.md` §1, `docs/spec/content/reload.md` §8): its defaults, its ranges, the
/// watcher refused in production, and the paths read from the configuration's folder.
#[test]
fn the_content_section_reaches_the_runtime() {
    let dir = Path::new("/srv/nosvibe");
    let config = Config::parse(SMALLEST).unwrap();
    let content = config.content(dir);
    assert_eq!(content.folder.as_deref(), Some(Path::new("/srv/nosvibe/content")));
    assert_eq!((content.watch, content.watch_ms, content.retain), (false, 1000, 8));
    assert_eq!(
        content.log.as_deref(),
        Some(Path::new("/srv/nosvibe/content-changes.jsonl"))
    );

    let development = SMALLEST.replace("[server]\n", "[server]\nmode = \"development\"\n");
    let section = "\n[content]\nwatch = true\nwatch_ms = 250\nretain = 3\nlog = \"/var/log/nosvibe/content.jsonl\"\n";
    let config = Config::parse(&format!("{development}{section}")).unwrap();
    let content = config.content(dir);
    assert_eq!((content.watch, content.watch_ms, content.retain), (true, 250, 3));
    assert_eq!(
        content.log.as_deref(),
        Some(Path::new("/var/log/nosvibe/content.jsonl"))
    );
    // The watcher is refused in production (D45: a release is applied by command).
    let refused = Config::parse(&format!("{SMALLEST}{section}"));
    assert!(
        matches!(refused, Err(ConfigError::Invalid(message)) if message.contains("content.watch")),
        "the watcher in production"
    );
    for (key, value, ok) in [
        ("watch_ms", "99", false),
        ("watch_ms", "100", true),
        ("watch_ms", "60000", true),
        ("watch_ms", "60001", false),
        ("retain", "0", false),
        ("retain", "1", true),
        ("retain", "64", true),
        ("retain", "65", false),
        ("log", "\"\"", false),
    ] {
        let text = format!("{SMALLEST}\n[content]\n{key} = {value}\n");
        assert_eq!(Config::parse(&text).is_ok(), ok, "{key} = {value}");
    }
    let unknown = format!("{SMALLEST}\n[content]\nfolder = \"x\"\n");
    assert!(
        matches!(Config::parse(&unknown), Err(ConfigError::Syntax(_))),
        "the folder is world.content"
    );
}

#[test]
fn a_shard_owns_whole_channels() {
    for (shards, ok) in [(0, false), (1, true), (3, true), (4, false)] {
        let text = format!("{}\n[world]\nshards = {shards}\n", with_channels("W", 3));
        assert_eq!(Config::parse(&text).is_ok(), ok, "shards = {shards}");
    }
    // Without channels one shard still runs (it owns nothing).
    assert!(Config::parse(&format!("{SMALLEST}\n[world]\nshards = 1\n")).is_ok());
    let clock = format!("{SMALLEST}\n[world]\nclock = \"fast\"\n");
    assert!(matches!(Config::parse(&clock), Err(ConfigError::Syntax(_))));
    // The game values are content (docs/spec/world/saves.md §1): no key for them here.
    let idle = format!("{SMALLEST}\n[world]\nmap_idle_seconds = 60\n");
    assert!(matches!(Config::parse(&idle), Err(ConfigError::Syntax(_))));
}

/// `dev.toml` points at the game data of the repository (`data/`), `dev-synthetic.toml` at its synthetic content, each
/// read from its own folder; the two files differ only there.
#[test]
fn the_development_files_find_their_content() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let config = Config::parse(DEV).unwrap();
    assert_eq!(config.content_path(dir), dir.join("../../data"));
    let content = content::load(&config.content_path(dir)).unwrap();
    assert!(content.map(ids::MapId::new(1)).is_some());
    let synthetic = Config::parse(DEV_SYNTHETIC).unwrap();
    assert_eq!(synthetic.content_path(dir), dir.join("../../synthetic-content"));
    let content = content::load(&synthetic.content_path(dir)).unwrap();
    assert!(content.map(ids::MapId::new(7)).is_some(), "the synthetic plaza");
    let settings = |text: &str| -> Vec<String> {
        text.lines()
            .filter(|line| !line.starts_with('#') && !line.starts_with("content = "))
            .map(str::to_owned)
            .collect()
    };
    assert_eq!(
        settings(DEV),
        settings(DEV_SYNTHETIC),
        "dev-synthetic.toml is dev.toml on the synthetic content"
    );
}

const TOKEN: &str = "0123456789abcdef0123456789abcdef";

/// MCP in production (`docs/spec/toolkit/commands.md` open question 1, settled by the owner, D32): MCP is off unless
/// configured, only on a loopback address, and the mode defaults to production.
#[test]
fn mcp_is_off_unless_configured_and_only_on_loopback() {
    let config = Config::parse(SMALLEST).unwrap();
    assert_eq!(config.control.mcp_bind, None);
    assert_eq!(config.mode(), control::Mode::Production);
    let dev = Config::parse(DEV).unwrap();
    assert_eq!(dev.mode(), control::Mode::Development);
    assert_eq!(dev.control.mcp_bind, None);

    let on = |bind: &str| format!("{SMALLEST}\n[control]\nmcp_bind = \"{bind}\"\ntoken = \"{TOKEN}\"\n");
    assert!(Config::parse(&on("127.0.0.1:4010")).is_ok());
    assert!(Config::parse(&on("[::1]:4010")).is_ok());
    for bind in ["0.0.0.0:4010", "192.168.1.2:4010", "[::]:4010"] {
        let refused = Config::parse(&on(bind));
        assert!(
            matches!(&refused, Err(ConfigError::Invalid(m)) if m.contains("loopback")),
            "{bind}: {refused:?}"
        );
    }
}

#[test]
fn the_control_token_and_connections_are_checked() {
    let with = |control: &str| Config::parse(&format!("{SMALLEST}\n[control]\n{control}\n"));
    assert!(with("token = \"short\"").is_err());
    assert!(with(&format!("token = \"{}\"", "x".repeat(257))).is_err());
    let config = with(&format!("token = \"{TOKEN}\"")).unwrap();
    // The variable is not set in tests: the file's token.
    assert_eq!(config.control_token().unwrap().unwrap().expose(), TOKEN);
    assert_eq!(Config::parse(SMALLEST).unwrap().control_token().unwrap(), None);
    assert!(with("max_connections = 0").is_err());
    assert!(with("max_connections = 65").is_err());
    assert_eq!(with("max_connections = 2").unwrap().control.max_connections, 2);
    assert!(with("bind = \"127.0.0.1:1\"").is_err());
    let mode = SMALLEST.replace("name = \"Small\"", "name = \"Small\"\nmode = \"testing\"");
    assert!(matches!(Config::parse(&mode), Err(ConfigError::Syntax(_))));
}

/// Council L1: a configuration that does not parse is reported by its line, column and the parser's reason, never by
/// its text: a line may hold the MCP token or the database's password, and `server run` prints the error.
#[test]
fn a_parse_error_never_shows_the_file_text() {
    let secret = "SECRET0123456789abcdef0123456789abcdef";
    let control = |tail: &str| format!("{SMALLEST}\n[control]\n{tail}\n");
    let cases = [
        // The token twice: the parser's rendering quotes the line.
        (
            control(&format!("token = \"{secret}\"\ntoken = \"{secret}\"")),
            "line 13, column 1: duplicate key",
        ),
        // Unquoted, not closed, or of the wrong type: the parser's reason may quote the value.
        (control(&format!("token = {secret}")), "line 12, column 9: "),
        (control(&format!("token = \"{secret}")), "line 12, column "),
        (
            control("token = 123456789012345678"),
            "line 12, column 9: invalid type: integer",
        ),
        (
            control("max_connections = \"123456789012345678\""),
            "line 12, column 19: invalid type",
        ),
        (
            SMALLEST.replace("name = \"Small\"", &format!("name = \"Small\"\nmode = \"{secret}\"")),
            "line 4, column 8: unknown variant",
        ),
    ];
    for (text, expected) in cases {
        let error = Config::parse(&text).unwrap_err();
        let shown = error.to_string();
        assert!(matches!(error, ConfigError::Syntax(_)), "{shown}");
        assert!(shown.starts_with(&format!("configuration: {expected}")), "{shown}");
        assert!(
            !shown.contains(secret) && !shown.contains("123456789012345678"),
            "{shown}"
        );
    }
    // The reason is cut at its first quote, and says so; a value the parser rewrote is not shown either.
    let unknown = Config::parse(&control("max_connections = 1.5")).unwrap_err();
    assert_eq!(
        unknown.to_string(),
        "configuration: line 12, column 19: invalid type: floating point (quoted text not shown)"
    );
}

/// Council L1, on the binary: `server run` with a duplicate token line prints the line and column, not the token.
#[test]
fn the_binary_never_prints_the_token_of_a_bad_file() {
    let secret = "SECRET0123456789abcdef0123456789abcdef";
    let dir = std::env::temp_dir().join(format!("nosvibe-config-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("server.toml");
    std::fs::write(
        &path,
        format!("{SMALLEST}\n[control]\ntoken = \"{secret}\"\ntoken = \"{secret}\"\n"),
    )
    .unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_server"))
        .args(["run", "--config"])
        .arg(&path)
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success());
    assert!(stderr.contains("line 13, column 1: duplicate key"), "{stderr}");
    assert!(!stderr.contains(secret), "{stderr}");
}

#[test]
fn the_debug_form_hides_the_token_and_the_database_url() {
    let text = SMALLEST.replace("postgres:///nosvibe", "postgres://u:dbsecret@h/n");
    let config = Config::parse(&format!("{text}\n[control]\ntoken = \"{}\"\n", "t".repeat(40))).unwrap();
    let shown = format!("{config:?}");
    assert!(
        !shown.contains("dbsecret") && !shown.contains(&"t".repeat(40)),
        "{shown}"
    );
}

/// The stop's end: the shutdown time from its start, or, when the world's recordings made it overrun, the database's
/// fifth after the world stopped (`docs/spec/toolkit/recorder.md` §5).
#[test]
fn the_stop_ends_at_its_grace_or_a_fifth_after_an_overrunning_world() {
    use server::commands::stop_end;
    let start = tokio::time::Instant::now();
    let grace = Duration::from_secs(10);
    // On time: the world stopped within its four fifths.
    assert_eq!(stop_end(start, grace, start + Duration::from_secs(8)), start + grace);
    // A world that waited for a recording until 40 s: the database still gets 2 s.
    let late = start + Duration::from_secs(40);
    assert_eq!(stop_end(start, grace, late), late + Duration::from_secs(2));
}
