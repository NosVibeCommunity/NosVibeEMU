//! Dropping a scratch database (`persistence::scratch`): a forced drop that PostgreSQL refuses because it may not end
//! a process on the database (an autovacuum worker visiting it: SQLSTATE 42501, "permission denied to terminate
//! process") is tried again until the process is gone, within a bound; any other error ends it at once. Before, the
//! first such refusal failed the test that dropped the database (seen under load on
//! `world::postgres::a_takeover_refused_by_a_shard_that_poisons_leaves_the_older_save_alone`).

use crate::support::runtime;
use persistence::scratch::retry_while;
use std::cell::Cell;
use std::time::Duration;

/// Why a fake drop fails.
#[derive(Debug, PartialEq, Eq)]
enum Refusal {
    /// A process on the database may not be ended (for now).
    ProcessInTheWay,
    /// Anything else.
    Other,
}

const EVERY: Duration = Duration::from_millis(1);

#[test]
fn a_drop_refused_while_a_process_is_in_the_way_is_tried_again_until_it_passes() {
    let tries = Cell::new(0);
    let dropped = runtime().block_on(retry_while(
        Duration::from_secs(5),
        EVERY,
        |refusal| *refusal == Refusal::ProcessInTheWay,
        async || {
            tries.set(tries.get() + 1);
            if tries.get() < 4 {
                Err(Refusal::ProcessInTheWay)
            } else {
                Ok(())
            }
        },
    ));
    assert_eq!(dropped, Ok(()));
    assert_eq!(tries.get(), 4);
}

#[test]
fn any_other_refusal_ends_the_drop_at_once() {
    let tries = Cell::new(0);
    let dropped = runtime().block_on(retry_while(
        Duration::from_secs(5),
        EVERY,
        |refusal| *refusal == Refusal::ProcessInTheWay,
        async || {
            tries.set(tries.get() + 1);
            Err(Refusal::Other)
        },
    ));
    assert_eq!(dropped, Err(Refusal::Other));
    assert_eq!(tries.get(), 1);
}

#[test]
fn a_process_that_stays_in_the_way_ends_the_drop_after_the_wait() {
    let tries = Cell::new(0);
    let started = std::time::Instant::now();
    let dropped = runtime().block_on(retry_while(
        Duration::from_millis(30),
        Duration::from_millis(5),
        |refusal| *refusal == Refusal::ProcessInTheWay,
        async || {
            tries.set(tries.get() + 1);
            Err(Refusal::ProcessInTheWay)
        },
    ));
    assert_eq!(dropped, Err(Refusal::ProcessInTheWay));
    assert!(tries.get() > 1, "tried again");
    assert!(started.elapsed() < Duration::from_secs(2), "within its bound");
}
