# NosVibeEMU

A game server emulator for the NosTale client, written in Rust from scratch: one process, every piece of state owned
by one thread, all tunable game data live-reloadable.

- **Status:** early development; no longer actively developed by its original author. Pull requests that meet the
  quality bar are reviewed and merged.
- **Licence:** [MIT](LICENSE).
- **Contributions:** see [CONTRIBUTING.md](CONTRIBUTING.md).

No game data is in this repository: the server reads a separate content folder, and the tests use the small
hand-written synthetic set in `synthetic-content/`.

- [AGENTS.md](AGENTS.md): the rules, the crate layout, the commands and the verification ladder.
- [docs/spec/](docs/spec/): a short spec per system, each rule with its source.
- [docs/architecture/](docs/architecture/): the crate graph and its rules.
