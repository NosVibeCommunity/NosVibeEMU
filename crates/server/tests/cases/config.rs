//! The configuration file.

use lobby::LobbyConfig;
use server::config::{Config, ConfigError};
use std::net::Ipv4Addr;
use std::time::Duration;

const DEV: &str = include_str!("../../dev.toml");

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
