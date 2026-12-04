//! The one integration-test binary of `testkit` (`AGENTS.md` §5): the lobby's flows over TCP with the headless
//! client, each case on the in-memory backend and on a scratch PostgreSQL database; the lobby with the real world's
//! runtime (`cases::world`); and the simulator (`cases::sim`).

mod support;

mod cases {
    mod channel;
    mod channel_move;
    mod characters;
    mod concurrency;
    mod failures;
    mod handover;
    mod headless;
    mod launcher;
    mod login;
    mod selection;
    mod sim;
    mod world;
}
