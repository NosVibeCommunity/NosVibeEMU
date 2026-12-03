//! Issuing launcher codes: what the game's launcher hands the client, which signs in with `NoS0577`.
//!
//! The reference server gets its codes from a separate web service; here an operator issues one with the server's
//! command (`server token issue <login>`) until a web front exists (`docs/spec/connection/login.md`, "Launcher login").

use crate::random::{self, RandomUnavailable};
use ids::AccountId;
use persistence::{AccountRepository, LauncherCodeDigest, NewLauncherToken, RepoError, Timestamp};
use std::fmt;
use std::time::Duration;

/// How long a new code may wait for its first login (the reference server's launcher backend: two minutes).
pub const DEFAULT_CODE_LIFETIME: Duration = Duration::from_secs(120);

/// A code could not be issued.
#[derive(Debug)]
pub enum IssueCodeError {
    /// The random generator failed.
    Random(RandomUnavailable),
    /// Storing the code failed (including [`RepoError::UnknownAccount`]).
    Repo(RepoError),
}

impl fmt::Display for IssueCodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Random(error) => error.fmt(f),
            Self::Repo(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for IssueCodeError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Random(error) => Some(error),
            Self::Repo(error) => Some(error),
        }
    }
}

/// Issues a new launcher code for `account`, valid for its first login until `lifetime` from now. Only the code's
/// digest is stored; the code itself is returned once.
///
/// # Errors
/// [`IssueCodeError`] when no code can be drawn or stored.
pub async fn issue_launcher_code(
    accounts: &dyn AccountRepository,
    account: AccountId,
    lifetime: Duration,
) -> Result<String, IssueCodeError> {
    let code = random::launcher_code().map_err(IssueCodeError::Random)?;
    let now = Timestamp::now();
    accounts
        .issue_launcher_token(NewLauncherToken {
            code: LauncherCodeDigest::of(code.as_bytes()),
            account,
            issued_at: now,
            expires_at: now.saturating_add(lifetime),
        })
        .await
        .map_err(IssueCodeError::Repo)?;
    Ok(code)
}
