//! Every process these tests (and the measurements, and the scenario runner's scratch server) start from the `server`
//! binary gets none of the caller's `NOSVIBE_*` variables (`testkit::server`): a shell set up for a shared database
//! must not point a scratch server, its `account create` or a measurement's fixtures at it. Council K1.

use std::ffi::OsString;
use std::path::Path;
use testkit::server::{CONTROL_TOKEN_VAR, DATABASE_URL_VAR, child_value, command_from};

/// The names `testkit` removes and sets are the ones the server reads.
#[test]
fn the_isolation_names_the_servers_variables() {
    assert_eq!(DATABASE_URL_VAR, server::config::DATABASE_URL_VAR);
    assert_eq!(CONTROL_TOKEN_VAR, server::config::CONTROL_TOKEN_VAR);
}

/// A caller with a shared database's URL, a token and anything else `NOSVIBE_*` (the measurement folder, the full
/// content, the test database's administration URL): the child gets the scratch URL, no token unless the caller sets
/// one, and none of the rest; other variables are inherited as they are.
#[test]
fn an_inherited_override_does_not_reach_a_started_server() {
    let inherited = [
        DATABASE_URL_VAR,
        CONTROL_TOKEN_VAR,
        "NOSVIBE_TEST_DATABASE_URL",
        "NOSVIBE_FULL_CONTENT",
        "NOSVIBE_SOMETHING_LATER",
        "PATH",
    ]
    .map(OsString::from);
    let mut command = command_from("server", "postgres://localhost/nosvibe_scratch_1", inherited);
    command.args(["run", "--config"]).arg(Path::new("server.toml"));
    assert_eq!(
        child_value(&command, DATABASE_URL_VAR),
        Some(Some("postgres://localhost/nosvibe_scratch_1".to_owned()))
    );
    for removed in [
        CONTROL_TOKEN_VAR,
        "NOSVIBE_TEST_DATABASE_URL",
        "NOSVIBE_FULL_CONTENT",
        "NOSVIBE_SOMETHING_LATER",
    ] {
        assert_eq!(child_value(&command, removed), Some(None), "{removed} removed");
    }
    assert_eq!(child_value(&command, "PATH"), None, "inherited as is");
}
