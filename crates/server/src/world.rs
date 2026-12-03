//! The world until Phase 2: logs every character handed over and acknowledges it.

use lobby::{WorldEntry, WorldExit, WorldGate, WorldRefused};

/// Takes every character in and logs it; the client then waits on a world that sends nothing yet.
#[derive(Debug, Default)]
pub struct StubWorld;

impl WorldGate for StubWorld {
    fn enter(&self, entry: WorldEntry) -> Result<(), WorldRefused> {
        tracing::info!(
            account = %entry.account,
            character = %entry.character.id,
            name = entry.character.name.as_str(),
            channel = %entry.channel,
            "world (stub): character entered"
        );
        Ok(())
    }

    fn leave(&self, exit: WorldExit) {
        tracing::info!(
            account = %exit.account,
            character = %exit.character,
            channel = %exit.channel,
            "world (stub): character left"
        );
    }
}
