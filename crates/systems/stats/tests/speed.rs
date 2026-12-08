//! `player.speed`'s values (`docs/spec/stats/api.md` §7a): 1 to 59 as the reference server's `speed` takes, `off` or
//! nothing to go back to the sheet's.

use game_api::CommandError;
use system_stats::speed::{USAGE, parse};

#[test]
fn speed_words() {
    assert_eq!(parse(None), Ok(None));
    assert_eq!(parse(Some("off")), Ok(None));
    assert_eq!(parse(Some("1")), Ok(Some(1)));
    assert_eq!(parse(Some("59")), Ok(Some(59)));
    for bad in ["0", "60", "-1", "fast", "256"] {
        assert_eq!(parse(Some(bad)), Err(CommandError::Usage(USAGE)), "{bad}");
    }
}
