//! The probe of live reload (plan §7.3, D47, `docs/spec/content/reload.md` §7): generated from the registry's
//! declarations, it changes one part at a time (`content::probe`'s mutations, plus a map removed under players) in a
//! world of probe players, and proves that every declared reader reads the new version, that every reconciler ran
//! on every instance it was due on and left the world as the version says, and that every client was told: then the
//! same after a rollback to the version before.
//!
//! For each case, twice (the change, then the rollback):
//!
//! 1. a read log is attached to every shard and a pin taken; the change set is prepared (`content::prepare`) and
//!    committed to every shard (`Simulator::commit_content`), which runs until every shard settled;
//! 2. the reconcile reports, the server-side checkers, the client models and the pin are checked;
//! 3. the standard activity runs (every player walks, turns, sits and stands, is teleported, takes a portal and
//!    moves channel; a new character enters; time passes a save and an idle-out);
//! 4. the readers are checked: every declared (reader, part) of a changed part read the new version at least once
//!    ("not exercised" otherwise, so the activity grows with the systems), nothing read an older version but through
//!    a pin; then the checkers and client models again, and no fault, no disconnect.
//!
//! [`run`] runs every case and lists every problem; the probe tests run it on the synthetic content (every pull
//! request) and on the full content (nightly, ignored).

mod checks;
mod model;
mod world;

pub use checks::{count_problems, item_problems};
pub use model::ClientModel;
pub use world::{CHANNELS, PIN_SYSTEM, PinReads, ProbeWorld, gear, registry};

use content::probe::{Focus, ProbeError};
use content::reload::ContentPart;
use content::{ChangeSet, Content, ContentVersion, Diff};
use game_api::Register;
use ids::Class;
use std::fmt;
use std::sync::Arc;

content::declare_reads!(
    /// What the probe itself reads to drive and check the world: every part, at use (it keeps nothing).
    pub struct ProbeReads {
        MapGrid: ReadAtUse,
        MapAttributes: ReadAtUse,
        Portals: ReadAtUse,
        WorldSettings: ReadAtUse,
        BaseSpeed: ReadAtUse,
        SpecialistRules: ReadAtUse,
    }
);

/// The class of the probe players, whose base speed the `BaseSpeed` mutation changes.
pub const PROBE_CLASS: Class = Class::Swordsman;

/// Why the probe could not run, or what it found wrong.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProbeFailure {
    /// Every problem, each naming its case and stage.
    pub problems: Vec<String>,
}

impl ProbeFailure {
    pub(crate) fn setup(problem: String) -> Self {
        Self {
            problems: vec![problem],
        }
    }
}

impl fmt::Display for ProbeFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "the probe found {} problems:", self.problems.len())?;
        for problem in &self.problems {
            write!(f, "\n- {problem}")?;
        }
        Ok(())
    }
}

impl std::error::Error for ProbeFailure {}

/// One case: a change of content.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Case {
    /// The mutation of a part (`content::probe::mutation`).
    Part(ContentPart),
    /// The probe's other base map removed, with players on it (`content::probe::remove_map`).
    MapRemoved,
}

impl fmt::Display for Case {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Part(part) => write!(f, "{part:?}"),
            Self::MapRemoved => f.write_str("map removed"),
        }
    }
}

/// Every case: one mutation per part (an exhaustive list: [`ContentPart::ALL`]), then a map removed.
#[must_use]
pub fn cases() -> Vec<Case> {
    ContentPart::ALL
        .into_iter()
        .map(Case::Part)
        .chain([Case::MapRemoved])
        .collect()
}

/// What one commit of a case did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stage {
    /// The version committed.
    pub version: ContentVersion,
    /// The parts it changed.
    pub parts: Vec<ContentPart>,
    /// The reconcile work of every shard, summed: (system, part, items run).
    pub reconciled: Vec<(&'static str, ContentPart, u64)>,
    /// Every (reader, part) of a changed part and how often it read the new version, all shards together.
    pub reads: Vec<(&'static str, ContentPart, u64)>,
}

/// What a case did: the change and the rollback.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CaseReport {
    /// The case.
    pub case: Case,
    /// The change.
    pub change: Stage,
    /// The rollback to the version before.
    pub rollback: Stage,
}

/// What a run of the probe did, case by case.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProbeReport {
    /// The focus of the mutations.
    pub focus: Focus,
    /// Every case.
    pub cases: Vec<CaseReport>,
}

/// Runs every case ([`cases`]) on `content`, each in a new probe world seeded with `seed`.
///
/// # Errors
/// [`ProbeFailure`] with every problem found, each naming its case and stage; or why the probe could not run.
pub fn run(content: &Arc<Content>, seed: u64) -> Result<ProbeReport, ProbeFailure> {
    run_with(content, seed, &[])
}

/// [`run`] with `extra` systems added to the probe world's (the probe's own tests: a system it must catch).
///
/// # Errors
/// As [`run`].
pub fn run_with(
    content: &Arc<Content>,
    seed: u64,
    extra: &[(&'static str, Register)],
) -> Result<ProbeReport, ProbeFailure> {
    let focus = content::probe::focus(content, PROBE_CLASS)
        .ok_or_else(|| ProbeFailure::setup("no focus: no base map with a portal and an open 3x3 square".to_owned()))?;
    let mut reports = Vec::new();
    let mut problems = Vec::new();
    for case in cases() {
        match run_case(content, focus, case, seed, extra) {
            Ok(report) => reports.push(report),
            Err(failure) => problems.extend(failure.problems),
        }
    }
    if problems.is_empty() {
        Ok(ProbeReport { focus, cases: reports })
    } else {
        Err(ProbeFailure { problems })
    }
}

/// Runs one case in a new probe world with `extra` systems.
///
/// # Errors
/// [`ProbeFailure`] with the case's problems.
pub fn run_case(
    content: &Arc<Content>,
    focus: Focus,
    case: Case,
    seed: u64,
    extra: &[(&'static str, Register)],
) -> Result<CaseReport, ProbeFailure> {
    let mut world = ProbeWorld::new(Arc::clone(content), focus, seed, extra)?;
    let changes = match case {
        Case::Part(part) => content::probe::mutation(part, content, &focus),
        Case::MapRemoved => content::probe::remove_map(content, world.away),
    }
    .map_err(|error: ProbeError| ProbeFailure::setup(format!("{case}: the mutation: {error}")))?;
    let mut problems = Vec::new();
    let change = stage(&mut world, case, "change", changes, &mut problems)?;
    // The rollback runs in a new probe world taken to the changed version without the change's activity: that activity
    // moves every client off the focus, through a portal and to the other channel (and the twin winds down), so a
    // rollback in the same world would find nobody to repair (PR #9 review).
    let changed = Arc::clone(&world.current);
    drop(world);
    let mut world = ProbeWorld::new(Arc::clone(content), focus, seed, extra)?;
    apply(&mut world, case, ChangeSet::between(content.source(), changed.source()))?;
    if world.current.digest() != changed.digest() {
        problems.push(format!(
            "{case}, rollback: the new world's change is not the first world's"
        ));
    }
    let back = ChangeSet::between(world.current.source(), content.source());
    let rollback = stage(&mut world, case, "rollback", back, &mut problems)?;
    if world.current.digest() != content.digest() {
        problems.push(format!("{case}, rollback: the digest is not the first version's"));
    }
    if problems.is_empty() {
        Ok(CaseReport { case, change, rollback })
    } else {
        Err(ProbeFailure { problems })
    }
}

/// Commits `changes` and lets the world settle, with no checks: the setup of the rollback's world.
fn apply(world: &mut ProbeWorld, case: Case, changes: ChangeSet) -> Result<(), ProbeFailure> {
    let prepared = content::prepare(&world.current, changes)
        .map_err(|refused| ProbeFailure::setup(format!("{case}, rollback setup: prepare refused it: {refused}")))?;
    let (next, diff, _) = prepared.into_parts();
    let next = Arc::new(next);
    world
        .sim
        .commit_content(Arc::clone(&next), Arc::new(diff))
        .map_err(|e| ProbeFailure::setup(format!("{case}, rollback setup: {e}")))?;
    world.current = next;
    world.pump()?;
    Ok(())
}

/// One commit and its checks (see the module documentation); problems are added to `problems`.
fn stage(
    world: &mut ProbeWorld,
    case: Case,
    name: &str,
    changes: ChangeSet,
    problems: &mut Vec<String>,
) -> Result<Stage, ProbeFailure> {
    let at = |what: &str| format!("{case}, {name}, {what}");
    let prepared = content::prepare(&world.current, changes)
        .map_err(|refused| ProbeFailure::setup(format!("{}: prepare refused it: {refused}", at("prepare"))))?;
    let (next, diff, _) = prepared.into_parts();
    let (next, diff): (Arc<Content>, Arc<Diff>) = (Arc::new(next), Arc::new(diff));
    let parts: Vec<ContentPart> = diff.parts().collect();
    if parts.is_empty() {
        problems.push(at("prepare: the change set changes no part"));
    }
    let previous = world.current.version();

    checks::attach_logs(world);
    let (pinner, key) = world.pin()?;
    let expected = checks::expected_items(world, &next, &diff);
    world
        .sim
        .commit_content(Arc::clone(&next), Arc::clone(&diff))
        .map_err(|e| ProbeFailure::setup(format!("{}: {e}", at("commit"))))?;
    world.current = Arc::clone(&next);
    world.pump()?;

    let reconciled = checks::reconciles(world, &diff, &expected, &mut |p| problems.push(at(&p)));
    checks::world(world, &mut |p| problems.push(at(&format!("after the reconcile: {p}"))));
    match world.read_pin(pinner, key)? {
        Some(read) if read == previous.get() => {}
        read => problems.push(at(&format!(
            "a pin of version {previous} read version {read:?} after the commit"
        ))),
    }

    world.activity()?;
    let reads = checks::readers(world, &parts, previous, &mut |p| problems.push(at(&p)));
    checks::world(world, &mut |p| problems.push(at(&format!("after the activity: {p}"))));
    Ok(Stage {
        version: next.version(),
        parts,
        reconciled,
        reads,
    })
}
