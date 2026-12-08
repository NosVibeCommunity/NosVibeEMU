//! The one integration-test binary of `server` (`AGENTS.md` §5).

mod cases {
    mod admin;
    mod args;
    mod chat_forms;
    mod budgets;
    mod commands;
    mod config;
    mod isolation;
    mod live;
    mod logs;
    #[cfg(unix)]
    mod terminal;
}
