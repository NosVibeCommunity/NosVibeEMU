//! Cancellation of a run by a signal (`docs/spec/toolkit/scenarios.md` §6): SIGINT (Ctrl-C) or SIGTERM sets one flag
//! that the Luau interrupt and every wait of a run look at, where they look at the run's deadline; the run then stops
//! with an "interrupted" outcome and its teardown runs as after any failure (the live server's clock let go, the
//! scratch server stopped and its database dropped). A second signal exits at once, without the teardown.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Whether a signal asked the run to stop.
pub static CANCELLED: AtomicBool = AtomicBool::new(false);

/// The exit status of a run a signal stopped: 128 + SIGINT, as a shell reports Ctrl-C.
pub const EXIT_INTERRUPTED: u8 = 130;

/// How long a wait runs at most before it looks at the flag again.
pub const POLL: Duration = Duration::from_millis(100);

/// What a step reports when the flag stopped it.
pub const INTERRUPTED: &str = "interrupted by a signal";

/// Asks the run to stop.
pub fn request() {
    CANCELLED.store(true, Ordering::SeqCst);
}

/// Whether a signal asked the run to stop.
#[must_use]
pub fn requested() -> bool {
    CANCELLED.load(Ordering::SeqCst)
}

/// The end of the next slice of a wait that ends at `until`: at most [`POLL`] from now, so the wait looks at the flag
/// at least that often.
#[must_use]
pub fn slice_end(until: Instant) -> Instant {
    until.min(Instant::now() + POLL)
}

/// Runs `future` on `runtime` to its end, unless a signal asks the run to stop first: then `None`, and the future is
/// dropped where it was (looked at before it starts and at least every [`POLL`]). The caller undoes what the future
/// may have done by then.
pub fn block_on_cancellable<F: std::future::Future>(runtime: &tokio::runtime::Runtime, future: F) -> Option<F::Output> {
    // The timers are made inside the runtime: a tokio timer needs its reactor when it is created.
    runtime.block_on(async {
        let mut future = std::pin::pin!(future);
        loop {
            if requested() {
                return None;
            }
            if let Ok(output) = tokio::time::timeout(POLL, future.as_mut()).await {
                return Some(output);
            }
        }
    })
}

/// Turns SIGINT and SIGTERM into [`request`] for the rest of the process (a thread of its own waits for them); the
/// second signal exits at once with [`EXIT_INTERRUPTED`].
///
/// # Errors
/// The operating system's error when the handlers cannot be installed.
#[cfg(unix)]
pub fn install() -> std::io::Result<()> {
    use tokio::signal::unix::{SignalKind, signal};
    let runtime = tokio::runtime::Builder::new_current_thread().enable_io().build()?;
    // Registered before the thread starts: a signal that comes right after is already ours.
    let (mut interrupt, mut terminate) = runtime.block_on(async {
        Ok::<_, std::io::Error>((signal(SignalKind::interrupt())?, signal(SignalKind::terminate())?))
    })?;
    std::thread::Builder::new().name("signals".into()).spawn(move || {
        runtime.block_on(async {
            loop {
                // Whichever comes first (no `select!`: tokio's macros are not in the tree).
                std::future::poll_fn(|cx| {
                    let interrupted = interrupt.poll_recv(cx).is_ready();
                    if terminate.poll_recv(cx).is_ready() || interrupted {
                        std::task::Poll::Ready(())
                    } else {
                        std::task::Poll::Pending
                    }
                })
                .await;
                if requested() {
                    eprintln!("scenario: a second signal: exiting without the teardown");
                    std::process::exit(i32::from(EXIT_INTERRUPTED));
                }
                eprintln!("scenario: interrupted: stopping the run and tearing down (a second signal exits at once)");
                request();
            }
        });
    })?;
    Ok(())
}

/// Without Unix signals there is nothing to install: Ctrl-C ends the process as before.
///
/// # Errors
/// Never.
#[cfg(not(unix))]
pub fn install() -> std::io::Result<()> {
    Ok(())
}
