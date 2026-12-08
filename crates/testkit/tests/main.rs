//! The one integration-test binary of `testkit` (`AGENTS.md` §5): the lobby's flows over TCP with the headless
//! client, each case on the in-memory backend and on a scratch PostgreSQL database; the lobby with the real world's
//! runtime (`cases::world`); and the simulator (`cases::sim`).

mod support;

/// The counting allocator, for the allocation budgets (`cases::budgets`) and the `memory` command's counters.
#[global_allocator]
static ALLOCATOR: telemetry::CountingAllocator = telemetry::CountingAllocator::new();

mod cases {
    mod bazaar;
    mod budgets;
    mod channel;
    mod channel_move;
    mod characters;
    mod commands;
    mod concurrency;
    mod content_live;
    mod failures;
    mod fight;
    mod handover;
    mod headless;
    mod launcher;
    mod login;
    mod player_commands;
    mod probe;
    mod reload;
    mod replay;
    mod respawns;
    mod rewards;
    mod selection;
    mod sheet;
    mod sim;
    mod swarm;
    mod world;
}
