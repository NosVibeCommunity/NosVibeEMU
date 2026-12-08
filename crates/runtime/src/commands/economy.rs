//! The host's economy commands (`docs/spec/economy/audit.md`, `durability.md`): `audit.check` (`$audit`, D142) and
//! `audit.realm` (`$audit_realm`, D155), queries of the store like the content dry run's counts, and for development
//! only `saves.fail`, which has the save worker answer the next saves failed (the scenarios' `world.fail_saves`, D141:
//! joint saves and saves with realm rows included, each one save).

use super::host::{host, spec};
use crate::runtime::Shared;
use control::{Availability, CommandsBuilder};
use game_api::{Access, Args, ChatForm, CommandError, Param, ParamKind, Role};
use serde_json::{Value, json};
use std::sync::Arc;

/// How `audit.check` reads in the chat: the counts, then the first mismatch's kind and values when there is one.
pub(crate) const AUDIT_CHAT: ChatForm = ChatForm::Template(
    "Audit of {name}: clean {clean:yesno}; {gold:n} gold, {items} items, {gold_events} gold events, {item_events} item \
     events[; first mismatch: {mismatch.kind}][, item {mismatch.item}][, event {mismatch.key}][, expected \
     {mismatch.expected}][, balance {mismatch.balance}][, gold {mismatch.gold}].",
);

/// The most saves one `saves.fail` call fails.
const MAX_FAILED_SAVES: u32 = 100;

/// Adds the economy's host commands.
pub(crate) fn register_economy(shared: &Arc<Shared>, commands: &mut CommandsBuilder) {
    host(
        commands,
        shared,
        spec(
            "audit.check",
            &["audit"],
            "Audits a character against its stored rows: the gold log's balances chain to the stored gold, every \
             stored item was created and not destroyed, every item created and not destroyed is stored, each changed \
             event names the values after it. Answers the counts and the first mismatch (null when clean).",
            const {
                &[Param::optional(
                    "player",
                    ParamKind::Player,
                    "the character (in game: yourself)",
                )]
            },
            Access {
                role: Role::GameMaster,
                changes_state: false,
            },
            Availability::Always,
        )
        .with_chat(AUDIT_CHAT),
        audit_check,
    );
    host(
        commands,
        shared,
        spec(
            "audit.realm",
            &["audit_realm"],
            "Audits every item transfer between characters (D155): each `sent` item event pairs with exactly one \
             `received` of the same item and ref, or with an escrow row holding the item; each `received` has its \
             `sent`; no item is stored with a character and in escrow at once. Answers the counts and the first \
             mismatch (null when clean).",
            &[],
            Access {
                role: Role::GameMaster,
                changes_state: false,
            },
            Availability::Always,
        ),
        audit_realm,
    );
    host(
        commands,
        shared,
        spec(
            "saves.fail",
            &[],
            "The save worker answers the next `count` saves failed, without writing them (development only: the \
             durable answer's failure path).",
            const {
                &[Param::required(
                    "count",
                    ParamKind::Integer,
                    "how many saves, 0 to 100 (0 stops)",
                )]
            },
            Access {
                role: Role::Administrator,
                changes_state: true,
            },
            Availability::Development,
        ),
        saves_fail,
    );
}

async fn audit_check(shared: Arc<Shared>, args: String) -> Result<Value, CommandError> {
    let args = Args::new(&args);
    let name = args
        .required("player")
        .map_err(|_| CommandError::Usage("audit.check <character>"))?;
    let data = shared
        .items
        .0
        .audit(name)
        .await
        .map_err(|error| {
            tracing::error!(%error, "reading an audit");
            CommandError::Refused("the store could not be read; try again")
        })?
        .ok_or(CommandError::NotFound("character"))?;
    let report = persistence::audit(&data);
    if !report.is_clean() {
        tracing::warn!(character = %report.character, report = %report.to_json(), "the audit found a mismatch");
    }
    serde_json::from_str(&report.to_json()).map_err(|_| CommandError::Refused("the audit's answer did not form"))
}

async fn audit_realm(shared: Arc<Shared>, _: String) -> Result<Value, CommandError> {
    let data = shared.items.0.audit_realm().await.map_err(|error| {
        tracing::error!(%error, "reading the realm audit");
        CommandError::Refused("the store could not be read; try again")
    })?;
    let report = persistence::audit_realm(&data);
    if !report.is_clean() {
        tracing::warn!(report = %report.to_json(), "the realm audit found a mismatch");
    }
    serde_json::from_str(&report.to_json()).map_err(|_| CommandError::Refused("the audit's answer did not form"))
}

async fn saves_fail(shared: Arc<Shared>, args: String) -> Result<Value, CommandError> {
    let usage = "saves.fail <count> (0 to 100)";
    let count = Args::new(&args)
        .required_number::<u32>("count")
        .map_err(|_| CommandError::Usage(usage))?;
    if count > MAX_FAILED_SAVES {
        return Err(CommandError::Usage(usage));
    }
    shared.hub.saves.fail_next(count);
    Ok(json!({ "failing": count }))
}
