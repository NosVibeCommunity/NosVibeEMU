//! The content service's answers as JSON (`docs/spec/content/reload.md` §6): the diff, the dry run's impact per
//! shard, the readers and reconcilers of each changed part, and what each shard did with a commit.
//!
//! Everything here is deterministic but the times, which are under one key (`timings_us`) so a transcript drops them
//! whole.

use content::reload::{ContentPart, ReloadPolicy};
use content::{ChangeSet, Changes, Diff, Touched};
use game_api::{ENGINE, Registry};
use ids::{ChannelId, MapId, PortalId};
use serde_json::{Map, Value, json};
use shard::{Impact, PinInfo, ReconcileReport};
use std::time::Duration;
use world::World;

/// A duration in microseconds, for `timings_us`.
pub(crate) fn micros(time: Duration) -> u64 {
    u64::try_from(time.as_micros()).unwrap_or(u64::MAX)
}

/// The files of a change set, in path order: each with the length of its new bytes, or removed.
pub fn files(changes: &ChangeSet) -> Value {
    changes
        .iter()
        .map(|(path, bytes)| match bytes {
            Some(bytes) => json!({ "path": path, "bytes": bytes.len() }),
            None => json!({ "path": path, "removed": true }),
        })
        .collect()
}

/// A part's name as a JSON key: `map_grid`, `map_attributes`, `portals`, `world_settings`, `base_speed`.
pub fn part_key(part: ContentPart) -> String {
    part.name().replace(' ', "_")
}

fn policy_name(policy: ReloadPolicy) -> &'static str {
    match policy {
        ReloadPolicy::ReadAtUse => "read_at_use",
        ReloadPolicy::Reconcile => "reconcile",
        ReloadPolicy::Pin => "pin",
    }
}

/// A typed ID in JSON: its number, or its text for a text key (`item:zts3e`) or a BCard sub-type (`3.1`).
trait Number: Copy {
    fn json(self) -> Value;
}

macro_rules! numbers {
    ($($id:ty),*) => {$(
        impl Number for $id {
            fn json(self) -> Value {
                Value::from(u64::from(self.get()))
            }
        }
    )*};
}

numbers!(
    MapId,
    PortalId,
    ids::ItemVnum,
    ids::CardId,
    ids::SkillVnum,
    ids::MonsterVnum,
    ids::ShellOptionId,
    ids::RuneId,
    ids::CellonOptionId
);

impl Number for ids::TextKey {
    fn json(self) -> Value {
        Value::from(self.to_string())
    }
}

impl Number for ids::SpawnId {
    fn json(self) -> Value {
        Value::from(self.to_string())
    }
}

/// A shop sign's number.
impl Number for u8 {
    fn json(self) -> Value {
        Value::from(self)
    }
}

/// A map drop's number.
impl Number for u32 {
    fn json(self) -> Value {
        Value::from(self)
    }
}

impl Number for content::effects::BCardId {
    fn json(self) -> Value {
        Value::from(self.to_string())
    }
}

fn ids<I: Number>(ids: &[I]) -> Value {
    ids.iter().map(|&id| id.json()).collect()
}

/// A list of classes, by their debug names.
fn classes(list: &[ids::Class]) -> Map<String, Value> {
    let mut value = Map::new();
    let classes: Vec<String> = list.iter().map(|class| format!("{class:?}")).collect();
    value.insert("classes".into(), json!(classes));
    value
}

fn changes<I: Number>(changes: &Changes<I>) -> Map<String, Value> {
    let mut part = Map::new();
    part.insert("added".into(), ids(changes.added()));
    part.insert("removed".into(), ids(changes.removed()));
    part.insert("changed".into(), ids(changes.changed()));
    part
}

/// The maps a part's change touches: `"all"`, or their IDs.
fn touched(touched: Touched<'_>) -> Value {
    match touched {
        Touched::None => json!([]),
        Touched::All => json!("all"),
        Touched::Maps(maps) => ids(maps),
    }
}

/// The diff: the parts that changed, each with its IDs and the maps it touches (`reload.md` §2), and its text.
pub fn diff(diff: &Diff) -> Value {
    let mut parts = Map::new();
    for part in diff.parts() {
        let mut value = match part {
            ContentPart::MapGrid => changes(diff.map_grid()),
            ContentPart::MapAttributes => {
                let mut value = Map::new();
                value.insert("changed".into(), ids(diff.map_attributes().changed()));
                value
            }
            ContentPart::Portals => changes(diff.portals()),
            ContentPart::WorldSettings => Map::new(),
            ContentPart::BaseSpeed => classes(diff.base_speed()),
            ContentPart::ItemStats => changes(diff.item_stats()),
            ContentPart::ItemAttributes => {
                let mut value = Map::new();
                value.insert("changed".into(), ids(diff.item_attributes().changed()));
                value
            }
            ContentPart::Cards => changes(diff.cards()),
            ContentPart::Skills => changes(diff.skills()),
            ContentPart::Monsters => changes(diff.monsters()),
            ContentPart::Shells => {
                let mut value = changes(diff.shells());
                value.insert("draws".into(), json!(diff.shell_draws()));
                value
            }
            ContentPart::Runes => {
                let mut value = changes(diff.runes());
                value.insert("levels".into(), json!(diff.rune_levels()));
                value
            }
            ContentPart::Cellons => changes(diff.cellons()),
            ContentPart::Tattoos => changes(diff.tattoos()),
            ContentPart::BaseStats => classes(diff.base_stats()),
            ContentPart::Formula => Map::new(),
            ContentPart::Texts => {
                let mut value = changes(diff.texts());
                value.insert("templates".into(), Value::Object(changes(diff.templates())));
                value
            }
            ContentPart::Spawns => changes(diff.spawns()),
            ContentPart::Drops => {
                let mut value = changes(diff.drops());
                value.insert("map_drops".into(), Value::Object(changes(diff.map_drops())));
                value
            }
            ContentPart::Progression => {
                let mut value = Map::new();
                value.insert("changed".into(), json!(diff.progression()));
                value
            }
            ContentPart::SpecialistRules => {
                let mut value = Map::new();
                value.insert("changed".into(), json!(diff.specialists()));
                value
            }
            ContentPart::CompanionRules => {
                let mut value = Map::new();
                value.insert("changed".into(), json!(diff.companions()));
                value
            }
            ContentPart::Dialogs => {
                let mut value = changes(diff.dialogs());
                value.insert("signs".into(), Value::Object(changes(diff.signs())));
                value
            }
            ContentPart::Shops => changes(diff.shops()),
            ContentPart::Recipes => changes(diff.recipes()),
            ContentPart::UpgradeRules
            | ContentPart::SocialRules
            | ContentPart::FamilyRules
            | ContentPart::BazaarRules => {
                let changed = match part {
                    ContentPart::SocialRules => diff.social_rules(),
                    ContentPart::FamilyRules => diff.family_rules(),
                    ContentPart::BazaarRules => diff.bazaar_rules(),
                    _ => diff.upgrade_rules(),
                };
                let mut value = Map::new();
                value.insert("changed".into(), json!(changed));
                value
            }
        };
        value.insert("maps".into(), touched(diff.maps(part)));
        parts.insert(part_key(part), Value::Object(value));
    }
    json!({ "parts": parts, "text": diff.to_string() })
}

/// The game data's counts (`content.status`, `data`).
pub fn data(content: &content::Content) -> Value {
    json!({
        "items": content.items().len(),
        "cards": content.cards().len(),
        "skills": content.skills().len(),
        "monsters": content.monsters().len(),
        "shell_options": content.shells().options().len(),
        "runes": content.runes().runes().len(),
        "cellon_options": content.cellons().options().len(),
        "tattoo_designs": content.tattoos().designs().len(),
        "classes": content.classes().all().len(),
        "texts": content.texts().len(),
        "bcard_templates": content.texts().templates().all().len(),
    })
}

/// The coverage report (`content.status`, `coverage`; plan §8.1): the totals per class, and per server id the
/// content's slots use, its uses, its class and its verification.
pub fn coverage(content: &content::Content) -> Value {
    use content::effects::CoverageClass;
    let report = content.coverage();
    let mut totals = Map::new();
    for class in CoverageClass::ALL {
        let class_totals = report.totals(class);
        totals.insert(
            class.name().into(),
            json!({ "ids": class_totals.ids, "uses": class_totals.uses }),
        );
    }
    let ids: Vec<Value> = report
        .entries()
        .map(|entry| {
            json!({
                "id": entry.id.to_string(),
                "uses": entry.uses,
                "class": entry.class.name(),
                "verification": entry.status.name(),
            })
        })
        .collect();
    json!({ "totals": totals, "ids": ids })
}

/// The texts' report (`content.status`, `texts`): the languages without texts, the keys each language lacks (they
/// fall back to `uk`), and the texts whose `%s` count differs from `uk`'s.
pub fn texts(content: &content::Content) -> Value {
    let report = content.texts().report();
    let fallbacks: Map<String, Value> = report
        .fallbacks
        .iter()
        .map(|(lang, missing)| (lang.code().to_owned(), json!(missing)))
        .collect();
    json!({
        "absent": report.absent.iter().map(|lang| lang.code()).collect::<Vec<_>>(),
        "fallbacks": fallbacks,
        "placeholders": report
            .placeholders
            .iter()
            .map(|(lang, key)| json!({ "lang": lang.code(), "key": key.to_string() }))
            .collect::<Vec<_>>(),
    })
}

/// Who reads each changed part and under which policy, and who reconciles it, in the order they run (the engine's
/// first): the plan's "readers and reconcilers of each changed part".
pub fn readers(registry: &Registry, diff: &Diff) -> Value {
    diff.parts()
        .map(|part| {
            let readers: Vec<Value> = registry
                .readers_of(part)
                .map(|(system, policy)| json!({ "system": system, "policy": policy_name(policy) }))
                .collect();
            let engine = shard::engine_reconcilers()
                .filter(|&(reconciled, _)| reconciled == part)
                .map(|_| ENGINE);
            let systems = registry
                .reconcilers()
                .iter()
                .filter(|entry| entry.part == part)
                .map(|entry| entry.system);
            let reconcilers: Vec<&str> = engine.chain(systems).collect();
            json!({ "part": part_key(part), "readers": readers, "reconcilers": reconcilers })
        })
        .collect()
}

/// A pin, as `content.status` and the dry run show it.
pub fn pin(pin: &PinInfo) -> Value {
    json!({
        "key": pin.key.get(),
        "system": pin.system,
        "version": pin.version.get(),
        "since_ms": pin.since.as_millis(),
    })
}

/// A shard's part of the dry run (`Shard::impact`).
pub fn impact(impact: &Impact) -> Value {
    let characters = |list: &[ids::CharacterId]| -> Value { list.iter().map(|c| Value::from(c.get())).collect() };
    let instances: Vec<Value> = impact
        .instances
        .iter()
        .map(|instance| {
            let parts: Vec<String> = instance.parts.iter().map(|&part| part_key(part)).collect();
            json!({
                "map": instance.map.get(),
                "channel": instance.channel.get(),
                "players": instance.players,
                "parts": parts,
            })
        })
        .collect();
    json!({
        "instances": instances,
        "on_removed_maps": characters(&impact.on_removed_maps),
        "on_redrawn_maps": characters(&impact.on_redrawn_maps),
        "on_blocked_cells": characters(&impact.on_blocked_cells),
        "speed_changes": characters(&impact.speed_changes),
        "pins": impact.pins.iter().map(pin).collect::<Vec<_>>(),
    })
}

/// Where each item of a reconcile ran (parallel to [`ReconcileReport::ran`]): its instance's map and channel, looked up
/// in the shard's world when the report is taken; none for a reconciler of the whole shard or an instance dropped
/// since. An instance's key is the shard's own (another server numbers them otherwise), so answers show its map and
/// channel.
pub fn places(report: &ReconcileReport, world: &World) -> Vec<Option<(MapId, ChannelId)>> {
    report
        .ran
        .iter()
        .map(|run| {
            run.instance
                .and_then(|instance| world.instance(instance))
                .map(|open| (open.map(), open.channel()))
        })
        .collect()
}

/// What a shard's reconcile did with a commit (`Shard::reconcile_report`): per (system, part) the items queued and
/// run, each item that ran with its instance's map and channel (`places`, from [`places`]), stale items, faults.
pub fn reconciled(report: &ReconcileReport, places: &[Option<(MapId, ChannelId)>]) -> Value {
    let counts: Vec<Value> = report
        .counts
        .iter()
        .map(|count| {
            json!({
                "system": count.system,
                "part": part_key(count.part),
                "queued": count.queued,
                "ran": count.ran,
            })
        })
        .collect();
    let runs: Vec<Value> = report
        .ran
        .iter()
        .enumerate()
        .map(|(index, run)| {
            let mut value = json!({ "system": run.system, "part": part_key(run.part) });
            if let (Some((map, channel)), Value::Object(value)) = (places.get(index).copied().flatten(), &mut value) {
                value.insert("map".into(), json!(map.get()));
                value.insert("channel".into(), json!(channel.get()));
            }
            value
        })
        .collect();
    json!({
        "items": counts,
        "runs": runs,
        "stale": report.stale,
        "faults": report.faults,
        "at_ms": report.at.as_millis(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn synthetic() -> content::Content {
        content::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../synthetic-content")).unwrap()
    }

    /// The diff names what changed per part, with the maps each touches; a world setting touches every map.
    /// A sign-only edit names its sign in the plan's JSON and text (PR #18 rider), not only the dialogs' empty lists.
    #[test]
    fn a_sign_only_edit_lists_its_sign() {
        let current = synthetic();
        let dialogs = String::from_utf8(current.source().file("dialogs.toml").unwrap().to_vec()).unwrap();
        let from = "id = 2\nservices = [15, 16]";
        assert!(dialogs.contains(from));
        let mut edit = ChangeSet::new();
        edit.write(
            "dialogs.toml",
            dialogs.replacen(from, "id = 2\nservices = [15]", 1).into_bytes(),
        );
        let prepared = content::prepare(&current, edit).unwrap();
        let value = diff(prepared.diff());
        let dialogs = &value["parts"]["dialogs"];
        assert_eq!(dialogs["changed"], json!([]));
        assert_eq!(dialogs["signs"], json!({ "added": [], "removed": [], "changed": [2] }));
        assert!(
            value["text"]
                .as_str()
                .unwrap()
                .contains("signs: added none; removed none; changed 2"),
            "{value}"
        );
    }

    #[test]
    fn the_diff_lists_each_changed_part_with_its_ids_and_maps() {
        let current = synthetic();
        let world = String::from_utf8(current.source().file("world.toml").unwrap().to_vec()).unwrap();
        let mut edit = ChangeSet::new();
        edit.write(
            "world.toml",
            world.replace("cooldown_ms = ", "cooldown_ms = 1").into_bytes(),
        );
        edit.remove("portals/portals.toml");
        let prepared = content::prepare(&current, edit).unwrap();
        let value = diff(prepared.diff());
        let parts = value["parts"].as_object().unwrap();
        assert_eq!(
            parts.keys().collect::<Vec<_>>(),
            ["portals", "world_settings"],
            "only the parts that changed, in part order"
        );
        assert_eq!(parts["world_settings"]["maps"], "all");
        let removed = parts["portals"]["removed"].as_array().unwrap();
        assert_eq!(removed.len(), current.portals().len());
        assert!(!parts["portals"]["maps"].as_array().unwrap().is_empty());
        assert_eq!(value["text"], prepared.diff().to_string());
    }

    #[test]
    fn the_status_reports_the_game_data_the_coverage_and_the_texts() {
        let content = synthetic();
        assert_eq!(data(&content)["items"], 105);
        assert_eq!(data(&content)["bcard_templates"], 12);
        let coverage = coverage(&content);
        let ids = coverage["ids"].as_array().unwrap();
        let proc = ids.iter().find(|entry| entry["id"] == "25.11").unwrap();
        assert_eq!(proc["uses"], 11);
        assert_eq!(coverage["totals"]["unknown"]["ids"], 0);
        let texts = texts(&content);
        assert_eq!(texts["fallbacks"]["de"], 4);
        assert_eq!(texts["absent"].as_array().unwrap().len(), 6);
    }

    /// Each changed part names its readers with their policies and its reconcilers, the engine's first.
    #[test]
    fn the_readers_and_reconcilers_of_each_changed_part() {
        let registry = game_api::RegistryBuilder::new().build().unwrap();
        let current = synthetic();
        let world = String::from_utf8(current.source().file("world.toml").unwrap().to_vec()).unwrap();
        let mut edit = ChangeSet::new();
        edit.write("world.toml", world.replace("mage = 13", "mage = 12").into_bytes());
        let prepared = content::prepare(&current, edit).unwrap();
        assert_eq!(prepared.diff().parts().collect::<Vec<_>>(), [ContentPart::BaseSpeed]);
        assert_eq!(
            readers(&registry, prepared.diff()),
            json!([{
                "part": "base_speed",
                "readers": [{ "system": ENGINE, "policy": "read_at_use" }],
                "reconcilers": [],
            }])
        );
        assert_eq!(diff(prepared.diff())["parts"]["base_speed"]["classes"], json!(["Mage"]));
    }
}
