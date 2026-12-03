//! The one integration-test binary of `server` (`AGENTS.md` §5).

mod cases {
    mod args;
    mod config;
    mod live;
    #[cfg(unix)]
    mod terminal;
}
