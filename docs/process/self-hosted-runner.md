# The self-hosted runner

One GitHub Actions runner on the agent VPS (`nosvibe-dev`, Ubuntu 26.04, 16 cores, 30 GB; owner, 2026-12-08: it
replaced the runner on the owner's WSL2 PC, which is stopped). It runs the nightly workflow (`nightly.yml`): the full
`xtask check` and the build-time budgets, later the heavy suites. Workflows select it with
`runs-on: [self-hosted, nosvibe-heavy]`.

The pull request gate (`ci.yml`) no longer runs here: since task 1.2 it runs on Blacksmith (D14, see
[below](#the-pull-request-gate-on-blacksmith)).

## Setup

| Item | Value |
|---|---|
| Runner | `nosvibe-vps` (the stopped WSL one: `nosvibe-wsl`), labels `self-hosted, Linux, X64, nosvibe-heavy`, registered on `NosVibeCommunity/NosVibeEMU` only |
| Linux user | `nosvibe-runner`, no sudo, no access to the owner's keys |
| Directory | `/home/nosvibe-runner/actions-runner` |
| Service | systemd `actions.runner.NosVibeCommunity-NosVibeEMU.nosvibe-vps.service`, installed with `svc.sh` |
| `PATH` | from `actions-runner/.path`: `/home/nosvibe-runner/.cargo/bin:/usr/local/bin:/usr/bin:/bin` |
| Rust | the user's own rustup with Rust 1.100.1, rustfmt and clippy |
| Shared tools | `/usr/local/bin`: `sccache`, `cargo-nextest`, `cargo-deny`, `cargo-hakari` (also `clang`, `mold`, `valgrind` from apt) |
| sccache | `build.rustc-wrapper` in `~/.cargo/config.toml`; 30 GiB cache set in `~/.config/sccache/config` |
| PostgreSQL | 18 on port 5433; role `nosvibe-runner` (`LOGIN CREATEDB`), peer authentication over the Unix socket |
| Build slots | `/var/lib/nosvibe/build-slots/{0,1}`, shared with the agents; `xtask` takes one before building, and the nightly fuzz build and the budgets run's install of `iai-callgrind-runner` take one with `flock` |
| Full content | `/srv/nosvibe/content`: a read-only checkout of the content repository's `dev`, refreshed hourly, readable by the runner's user; `budgets.yml` names it in `NOSVIBE_FULL_CONTENT` (`docs/spec/toolkit/budgets.md` §2) |

The service reads `PATH` only from `.path` when it starts: after changing that file, restart the service. Jobs keep
the checkout and its `target/` between runs (the workflows check out with `clean: false`), so builds start warm.

## Updating the tools

As `nosvibe-runner`: `rustup update` or `rustup toolchain install <version> -c rustfmt -c clippy` when
`rust-toolchain.toml` changes. The shared tools are rebuilt by the brain with `cargo install --locked` into
`/usr/local/bin` (D3), for the agents and the runner at once.

The runner application updates itself. To update or repair it by hand, or to register it again (for example after
it was removed on GitHub):

1. As the owner: `gh api -X POST repos/NosVibeCommunity/NosVibeEMU/actions/runners/registration-token --jq .token`
   (valid for one hour).
2. As root: `cd /home/nosvibe-runner/actions-runner && ./svc.sh stop`.
3. As `nosvibe-runner`, in the same directory (a newer release can be unpacked over it first):
   ```
   ./config.sh --url https://github.com/NosVibeCommunity/NosVibeEMU --token <token> --name nosvibe-vps \
     --labels nosvibe-heavy --unattended --replace
   ```
   `self-hosted`, `Linux` and `X64` are added automatically.
4. As root: `./svc.sh install nosvibe-runner` (only if the service was uninstalled), then `./svc.sh start` and
   `./svc.sh status`.
5. Check it shows as online: `gh api repos/NosVibeCommunity/NosVibeEMU/actions/runners --jq '.runners[].status'`.

## Rules

- **Going public (plan §13.2):** once the repository is public and forks are possible, no workflow that runs code
  from pull requests may use this runner. `ci.yml` already runs on Blacksmith; the runner keeps only `schedule` and
  `workflow_dispatch` workflows on branches of this repository, and fork pull requests need approval before any
  workflow runs.
- No secrets on the runner beyond what a workflow needs; read-only access to `NosVibeEMU-content` (a deploy key)
  arrives in Phase 3.
- The runner competes with the agents for the two build slots, so a nightly run may wait for one.

## The pull request gate on Blacksmith

`ci.yml` runs on `blacksmith-4vcpu-ubuntu-2404`: a fresh VM per run with the GitHub Ubuntu image, 4 vCPU and 16 GB.
It needs no repository variable or secret; the Blacksmith GitHub app on the organisation is all it needs.

| Item | How the job gets it |
|---|---|
| Rust | `rustup toolchain install` reads `rust-toolchain.toml` (1.100.1, rustfmt, clippy) |
| clang, mold | clang from the runner image; mold 2.40.4 from its GitHub release, checked against its SHA-256 (the linker setup of `.cargo/config.toml`) |
| cargo-nextest, cargo-deny, cargo-hakari | built once with `cargo install --locked` at the versions of task 0.0 into `~/.cargo-tools`, then restored from the cache; a new version changes the cache key |
| PostgreSQL | a `postgres:18` service container; `NOSVIBE_TEST_DATABASE_URL` points the PostgreSQL tests at it |
| Warm build | `actions/cache` (served by Blacksmith's colocated cache) of the cargo registry and `target/`, keyed by the toolchain and `Cargo.lock` |
| Build slots | none on the VM: xtask falls back to slots under `~/.cache`, and `CARGO_BUILD_JOBS=4` uses every core |

sccache is not used there: Blacksmith does not serve its GitHub cache backend, and the cache of `target/` already
holds the dependencies.

**Minutes.** The free plan has 3,000 two-vCPU minutes a month; the 4-vCPU size counts double. A pull request
checks only the crates it touches (`--affected`), a push to `dev` the whole workspace. Measured with a temporary
push trigger on the task 1.2 branch (whole workspace, `cargo xtask check`, 99 tests with PostgreSQL), from the run's
creation to its end:

| Run | Total | Main steps |
|---|---|---|
| Cold: no cache at all | 5 min 54 s | building the cargo tools 4 min 2 s, `xtask check` 53 s, apt 26 s |
| Warm, apt for mold | 1 min 39 s | apt 58 s, `xtask check` 8 s, cache restores 3 s |
| Warm, mold from its release (current) | 44 s | `xtask check` 6 s, toolchain 7 s, cache restores 4 s, mold 1 s |

The cargo tools rebuild only when their versions change or their cache entry is evicted; `target/` rebuilds from
the newest older entry when `Cargo.lock` or the toolchain changes.

**Cache.** Entries are scoped by branch like GitHub's: a pull request restores what its base branch saved, so the
first run after a dependency change on `dev` is the cold one. Entries unused for 7 days are evicted.
