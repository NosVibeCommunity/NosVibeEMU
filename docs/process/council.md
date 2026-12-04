# The review council

The exact procedure the root ("brain") agent follows before opening every pull request. Background: plan §13.3.

## 1. When it runs, and what must exist first

The council runs after implementation and **before** the pull request is opened. Do not start it until:

- the work is committed on its branch `feature/<system>-<topic>` (base `dev`);
- the implementation agent has run the verification ladder (`AGENTS.md` §4) and written the evidence block, and every
  rung that exists passed (`xtask verify` once it exists). The block names any rung that does not exist yet. A failing
  rung is fixed first: the council reviews code that passes. `xtask council prepare` refuses an evidence block written
  at another commit, from a tree with uncommitted changes, or with a failing check;
- the branch is a whole **batch** of related work, not a small change: one council and one Greptile review per batch.
  A batch is a whole system or a whole phase part, **whatever its size: there is no line limit** (owner, 2026-12-04).
  Split only for a real reason (independent parts that should land apart, a review tool that cannot take the diff);
- the spec exists. For a game system it is `docs/spec/<system>/`. For a Phase 0 foundation task it is the task's
  section in `docs/plan/phase-0.md`.

## 2. Reviewers

The council runs **one round per batch** (owner, 2026-12-04; §4). The round uses three **fresh** reviewers (new sessions, no memory of earlier rounds): GPT 6.2 Sol, Claude Opus 5.5
and Gemini 4 Neon, started in parallel, all at **high** effort. All three get the **identical** brief (§3), and each
reviews **all** changes on the branch in full against every item of its "What to check" list: correctness against the
spec, architecture and contract rules, performance, memory and live reload. There are no angles and no rotation
(decision D11 in `docs/plan/phase-0.md`).

For a very large batch the brain may point all reviewers to the areas with the most risk, but every reviewer still
reviews everything.

## 3. Reviewer brief template

Fill the placeholders and send the identical brief to each reviewer. `{previous_round}` is "None: this is round 1." or
the findings and answers of the previous round (§5). `{focus}` is "None." or, for a very large batch, the areas with
the most risk (§2).

```text
You are a reviewer on the NosVibeEMU review council. NosVibeEMU is a NosTale game server emulator in Rust.

READ-ONLY. Do not build, test, run or edit anything. Do not commit. Trust the evidence block below: the checks it
reports have run. You may read any file in the repository.

Read:
- the diff: git diff {base}...{branch}
- the spec: {spec_paths}
- AGENTS.md (repository rules), and any other repository file you need.
- the reference server (AGENTS.md §1.1), to check behaviour against: {reference_path}

Evidence block from the implementer:
{evidence_block}

Previous round:
{previous_round}
If there is a previous round, check each answer. Re-raise a finding only if the answer is wrong or the fix is
incomplete, and say why.

Review ALL changes on the branch in full, against every item below. Two other reviewers get this same brief; do not
leave anything to them.
Areas with the most risk (look at them first, then review everything else just as fully): {focus}

What to check:
- Correctness against the spec. Does the code do what the spec says, all of it and nothing more? Check every rule,
  boundary and rounding case, error and edge path, and the open questions (nothing guessed where the spec says
  "open"). Are tests present for real logic, with the evidence linked (AGENTS.md §5)? Does any test only restate the
  implementation?
- Architecture and contract rules. Hard rules of AGENTS.md §1: the reference server used only as §1.1 allows (code
  reworked, never named), a short spec with sources alongside the code, no game
  data or secrets, contract changes (ids, proto, game-api, migrations, CI, new dependencies) in their own commits and
  listed in the pull request description, no unsafe outside proto and telemetry, determinism in game crates (no wall
  clock, global randomness, I/O; fixed-order collections), permissive licences. Dependency rules and registration
  (§2), compile-time rules (§6: crate size, generics at boundaries, proc-macros, default-features = false), branch
  and pull-request rules (§7).
- Performance and memory. Plan §6: nothing touches state outside its owning shard thread, no polling, broadcasts
  encoded once, bounded queues, small entity structs, panics contained. Plan §11: allocations or copies on hot paths,
  work that scales with the world instead of the active part, anything that threatens a target in the table.
- Live reload. Plan §7: live state holds IDs, never definitions; every content kind read is declared with a reload
  policy (ReadAtUse, Reconcile, Pin); no derived data kept without a reconciler.

Rules for findings:
- Each finding is a concrete defect: a file, a line, and a scenario where it fails or breaks a written rule.
- No style preferences, no "consider", no speculation without a scenario. If you find nothing, say so.
- Severity: blocker = wrong behaviour, broken rule in AGENTS.md, or a contract change not listed in the description;
  major = a real defect that must be fixed before merging but is limited in scope; minor = a small real defect.

Score the change 1-10 with this rubric ("would merge into dev as is"):
10 merge now, nothing to fix. 8 merge now; only minors. 6 not yet: one or more majors.
4 not yet: a blocker, or many majors. 2 wrong approach; redo.
Any open blocker caps the score at 5. Majors pull it below 8. Minors alone allow 8 or more.

Reply with exactly this format and nothing else:
SCORE: <1-10>   (rubric: would merge into dev as is)
FINDINGS:
- [blocker|major|minor] <file>:<line> — <defect>. Failure: <concrete scenario>. Fix: <suggestion>.
```

## 4. Aggregation and gate

After the three replies:

1. **Average** the three scores (one decimal). A reply that does not follow the format is sent back once to the same
   reviewer to be reformatted; it is not re-reviewed.
2. **De-duplicate** findings: the same defect at the same place, reported by several reviewers, becomes one finding
   with the highest severity given and all reporters noted. Number them `R<round>-<n>` (for example `R1-3`).
3. **One round, no gate** (owner, 2026-12-04: "One council round, then fix, and then PR. Greptile and Devin should
   find the issues that were left"): the numbered findings go to the implementer, who fixes or answers each one and
   checks every fix against each caller and concurrent path (no second round re-reviews the fixes). The pull request
   then opens, with any unresolved findings listed; the pull request's review bots (§7) are the second look. The score
   is recorded, not gated on. (Earlier the gate was an average of 8 over at most 3, then 2 rounds.)

The brain does not drop findings it disagrees with: every finding gets an answer.

## 5. Answer format for the implementer

The implementer answers every finding of the round, one line each, then commits:

```
R1-1 fixed in <sha>
R1-2 not fixed: <reason with evidence: spec section, file:line, test name, or measurement>
```

"I disagree" is not evidence. All fixes of the round are pushed together, once. If the owner asks for a second round on
a batch, its `{previous_round}` is the full list of findings with these answers; the reviewers read the new diff
against `{base}`.

## 6. Recording the result

No council files are committed to the repository. The pull request description carries a short summary under the
evidence block:

```
### Council
| Round | GPT 6.2 Sol | Claude Opus 5.5 | Gemini 4 Neon | Average |
|---|---|---|---|---|
| 1 | 6 | 7 | 8 | 7.0 |
Findings: <n> (R1-1 … R1-n): fixed <n>, answered <n>
Unresolved: R1-2 [major] <file>:<line> — <defect>. Answer: not fixed: <reason>. | none
```

## 7. After the pull request opens: Greptile and merge

1. Greptile and Devin review the pull request. Collect both bots' findings, then fix (reply with the commit SHA) or
   answer each with evidence in its review thread, in the same format as §5, and push all fixes once.
2. The brain merges into `dev` only when **Greptile's confidence score is 5/5** and **CI is green** (once CI exists).
   Pull requests with contract changes merge the same way; the owner reviews those changes in the `dev → main` review
   of the system. Each push can trigger a new Greptile review, which costs money: push all fixes of a round at once.
