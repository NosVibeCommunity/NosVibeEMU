//! The one integration-test binary of `net` (`AGENTS.md` §5): the rate limiter and admission with chosen instants,
//! and the connections over real TCP on the loopback.

mod cases {
    pub mod admission;
    pub mod channel;
    pub mod login;
    pub mod outbox;
    pub mod rate;
    pub mod support;
}
