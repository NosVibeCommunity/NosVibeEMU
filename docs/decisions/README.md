# Decisions

Every decision that shapes the code or the process and is not already in [the plan](../plan.md) is recorded here, one
short file per decision.

- **File name:** `NNNN-short-title.md`, numbered in order (`0001-...`, `0002-...`). Numbers are never reused.
- **Contents**, a page at most:
  - **Status:** proposed, accepted, or superseded by `NNNN`.
  - **Date** and who decided (the owner for anything that touches a contract).
  - **Context:** the problem, in a few lines.
  - **Decision:** what was chosen.
  - **Consequences:** what this makes easier or harder; what was rejected and why.
- A decision is never edited after it is accepted, except to mark it superseded. A change of mind is a new decision.
- A pull request that makes a decision adds its file in the same pull request.
