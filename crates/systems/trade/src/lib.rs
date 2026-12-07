//! Trade (task 8.7, D166; `docs/spec/trade/exchange.md`): two players of one map instance exchange items and gold.

use game_api::Registrar;

/// The system's name in the registry.
pub const NAME: &str = "trade";

/// Registers the trade system.
pub fn register(r: &mut Registrar<'_>) {
    let _ = r;
}
