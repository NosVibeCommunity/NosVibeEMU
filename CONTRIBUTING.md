# Contributing

Pull requests are welcome. The original author no longer works on the project actively, but reviews pull requests and
merges the ones that meet the project's quality bar.

What a pull request needs:

- It follows the rules in [AGENTS.md](AGENTS.md): game data only in `data/` (generated files regenerated, never
  edited), deterministic game crates, no `unsafe` outside `proto` and `telemetry`, permissive dependencies only,
  contract changes in their own commits.
- A system's behaviour comes with its short spec in `docs/spec/<system>/` (packets, rules and the source of each rule,
  open questions instead of guesses) and its scenarios in `scenarios/<system>/`.
- `cargo xtask verify` passes, and its evidence block (written to `target/evidence.md`) is pasted into the pull
  request description.
- One coherent piece of work per pull request, branched from `dev` and opened into `dev`.

Issues (bug reports, observations from the real game, packet captures you made yourself) are welcome too. Never attach
game files or anything you do not have the right to share.

By contributing you agree that your contribution is licensed under the [MIT License](LICENSE).
