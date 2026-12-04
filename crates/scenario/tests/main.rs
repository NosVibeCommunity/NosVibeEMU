//! The one integration-test binary of `scenario` (`AGENTS.md` §5): the repository's scenarios twice in the simulator
//! against their golden transcripts (the ladder's second rung, on every `xtask check`), the API's generated files,
//! the packet shapes, the API's rules on small scripts, fixtures and JSON values.

mod support;

mod cases {
    mod api;
    pub mod cli;
    mod fixtures;
    mod json;
    pub mod live_mcp;
    mod replay;
    mod scratch;
    mod shapes;
    mod suite;
    mod waits;
}
