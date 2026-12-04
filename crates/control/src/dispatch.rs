//! [`Dispatch`]: how a shard command reaches the shards. `runtime` implements it (its shard threads); the front ends
//! call it and join the answers by the command's reach ([`join`]).

use crate::command::Caller;
use game_api::{CommandError, Reach};
use serde_json::Value;
use std::fmt;
use std::future::Future;
use std::pin::Pin;

/// Why a shard did not answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DispatchError {
    /// The shard's inbox holds as many outside messages as it admits: try again later.
    Busy,
    /// The shard stopped or failed.
    Gone,
}

impl fmt::Display for DispatchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Busy => "a shard is busy",
            Self::Gone => "a shard is gone",
        })
    }
}

impl std::error::Error for DispatchError {}

/// One shard's answer to a command.
pub type ShardAnswer = Result<Result<String, CommandError>, DispatchError>;

/// What [`Dispatch::every_shard`] returns: each shard's answer, in shard order.
pub type ShardAnswers<'a> = Pin<Box<dyn Future<Output = Vec<ShardAnswer>> + Send + 'a>>;

/// The way to the shards.
pub trait Dispatch: Send + Sync {
    /// Runs the shard command `name` with keyed `args` on every shard, and gives each shard's answer in shard order.
    /// A [`Caller::Player`] is the caller on the shard of its channel and the operator on the others (the front end
    /// checked its role).
    fn every_shard<'a>(&'a self, name: &'a str, args: &'a str, caller: &'a Caller) -> ShardAnswers<'a>;
}

/// Why the shards' answers do not make one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JoinError {
    /// A shard answered with an error (the first one, in shard order).
    Command(CommandError),
    /// A shard did not answer.
    Dispatch(DispatchError),
    /// A shard of an [`Reach::Every`] command answered something that is not a JSON array (a bug in the command).
    NotAList,
}

/// The answers of every shard made one, by `reach`:
///
/// - [`Reach::Every`]: every shard must answer, each a JSON array; the arrays are joined in shard order. The first
///   error, in shard order, is the answer instead: a list with a shard missing would look complete.
/// - [`Reach::Find`]: the first shard that answers is the answer (one shard holds the target). When none does, the
///   first error that is not [`CommandError::NotFound`] (the target is there, something else is wrong, or a shard
///   did not answer), else the first `NotFound`.
///
/// # Errors
/// [`JoinError`] as above.
pub fn join(reach: Reach, answers: Vec<ShardAnswer>) -> Result<String, JoinError> {
    match reach {
        Reach::Every => {
            let mut joined = Vec::new();
            for answer in answers {
                let text = answer.map_err(JoinError::Dispatch)?.map_err(JoinError::Command)?;
                match serde_json::from_str::<Value>(&text) {
                    Ok(Value::Array(items)) => joined.extend(items),
                    _ => return Err(JoinError::NotAList),
                }
            }
            Ok(Value::Array(joined).to_string())
        }
        Reach::Find => {
            let mut not_found = None;
            let mut other = None;
            for answer in answers {
                match answer {
                    Ok(Ok(text)) => return Ok(text),
                    Ok(Err(error @ CommandError::NotFound(_))) => {
                        not_found.get_or_insert(JoinError::Command(error));
                    }
                    Ok(Err(error)) => {
                        other.get_or_insert(JoinError::Command(error));
                    }
                    Err(error) => {
                        other.get_or_insert(JoinError::Dispatch(error));
                    }
                }
            }
            Err(other
                .or(not_found)
                .unwrap_or(JoinError::Command(CommandError::NotFound("shard"))))
        }
    }
}
