//! The one integration-test binary of `xtask` (`AGENTS.md` §5). Fixtures live in `tests/fixtures/`; metadata fixtures
//! write `$ROOT` where `cargo metadata` has the absolute workspace root.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use xtask::metadata::Metadata;

fn fixture(rel: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(rel)
}

fn read(rel: &str) -> String {
    std::fs::read_to_string(fixture(rel)).unwrap()
}

/// A metadata fixture whose `$ROOT` is `root` (a fixture directory).
fn metadata(rel: &str, root: &str) -> Metadata {
    Metadata::parse(&read(rel).replace("$ROOT", &fixture(root).to_string_lossy())).unwrap()
}

fn set(items: &[&str]) -> BTreeSet<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

mod args {
    use xtask::args::{Command, parse};

    fn words(line: &str) -> Vec<String> {
        line.split_whitespace().map(str::to_owned).collect()
    }

    #[test]
    fn mem_and_bench() {
        assert_eq!(parse(&words("mem")), Ok(Command::Mem { sim: false }));
        assert_eq!(parse(&words("mem --sim")), Ok(Command::Mem { sim: true }));
        assert_eq!(parse(&words("bench")), Ok(Command::Bench));
        assert!(parse(&words("mem --live")).is_err());
        assert!(parse(&words("bench --sim")).is_err());
    }

    #[test]
    fn check_flags() {
        assert_eq!(
            parse(&words("check")),
            Ok(Command::Check {
                affected: false,
                base: None
            })
        );
        let base = Some("origin/main".to_owned());
        assert_eq!(
            parse(&words("check --affected --base origin/main")),
            Ok(Command::Check { affected: true, base })
        );
        assert!(
            parse(&words("check --base origin/main")).is_err(),
            "--base without --affected"
        );
        assert!(
            parse(&words("check --affected --base")).is_err(),
            "--base without a value"
        );
        assert!(
            parse(&words("check --affected --base --x")).is_err(),
            "a flag is not a ref"
        );
        assert!(parse(&words("check --all")).is_err());
    }

    #[test]
    fn other_commands() {
        assert_eq!(
            parse(&words("council prepare")),
            Ok(Command::CouncilPrepare { branch: None })
        );
        let branch = Some("feature/x".to_owned());
        assert_eq!(
            parse(&words("council prepare feature/x")),
            Ok(Command::CouncilPrepare { branch })
        );
        assert_eq!(
            parse(&words("buildtime --check")),
            Ok(Command::Buildtime {
                check: true,
                compare_jobs: false
            })
        );
        assert_eq!(
            parse(&words("buildtime --compare-jobs --check")),
            Ok(Command::Buildtime {
                check: true,
                compare_jobs: true
            })
        );
        assert!(parse(&words("buildtime --check --check")).is_err());
        assert!(parse(&words("buildtime --jobs")).is_err());
        assert_eq!(parse(&[]), Ok(Command::Help));
        assert!(parse(&words("council prepare a b")).is_err());
        assert!(parse(&words("verify --fast")).is_err());
    }
}

mod slot {
    use std::fs::File;
    use std::time::Duration;
    use xtask::slot::{take_first_free, try_take};

    #[test]
    fn takes_a_free_slot_and_reports_when_all_are_taken() {
        let dir = std::env::temp_dir().join(format!("xtask-slots-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let open = |i: usize| File::create(dir.join(i.to_string())).unwrap();
        let (zero, one) = (open(0), open(1));
        // `flock` locks belong to an open file, so separate handles in one process conflict like two processes.
        zero.lock().unwrap();
        one.lock().unwrap();
        assert!(try_take(&dir).unwrap().is_none(), "both slots are held");
        drop(one);
        let slot = try_take(&dir).unwrap().expect("slot 1 was released");
        assert_eq!(slot.index, 1);
        drop(zero);
        assert_eq!(take_first_free(&dir, Duration::ZERO).unwrap().index, 0);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_waiter_takes_whichever_slot_frees_first() {
        let dir = std::env::temp_dir().join(format!("xtask-slots-wait-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let open = |i: usize| File::create(dir.join(i.to_string())).unwrap();
        let (zero, one) = (open(0), open(1));
        zero.lock().unwrap();
        one.lock().unwrap();
        // Slot 1 frees up while slot 0 stays held for the whole test: the waiter must not wait on slot 0.
        let release = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            drop(one);
        });
        let slot = take_first_free(&dir, Duration::from_millis(10)).unwrap();
        assert_eq!(slot.index, 1);
        release.join().unwrap();
        drop((slot, zero));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

mod affected {
    use super::{metadata, set};
    use xtask::affected::{Scope, scope_for};

    fn scope(files: &[&str]) -> Scope {
        scope_for(&set(files), &metadata("workspace.json", "."))
    }

    fn packages(names: &[&str]) -> Scope {
        Scope::Packages(names.iter().map(|s| (*s).to_owned()).collect())
    }

    #[test]
    fn a_system_change_rebuilds_the_system_game_and_server() {
        assert_eq!(
            scope(&["crates/systems/canary/src/lib.rs"]),
            packages(&["game", "server", "system-canary"])
        );
    }

    #[test]
    fn a_change_in_ids_reaches_its_dependents_transitively() {
        assert_eq!(
            scope(&["crates/ids/src/lib.rs"]),
            packages(&["ids", "packets", "server"])
        );
    }

    #[test]
    fn the_longest_directory_wins_and_names_are_not_prefixes() {
        assert_eq!(
            scope(&["crates/proto-derive/src/lib.rs"]),
            packages(&["packets", "proto-derive", "server"])
        );
        assert_eq!(scope(&["xtask/tests/fixtures/workspace.json"]), packages(&["xtask"]));
    }

    #[test]
    fn workspace_hack_reaches_every_member_but_the_excluded_ones() {
        let Scope::Packages(names) = scope(&["crates/workspace-hack/Cargo.toml"]) else {
            panic!("not a package list")
        };
        assert_eq!(names.len(), 15, "{names:?}");
        let excluded = ["ids", "packets", "proto", "proto-derive", "xtask"];
        assert!(!names.iter().any(|n| excluded.contains(&n.as_str())), "{names:?}");
    }

    #[test]
    fn files_outside_every_package_mean_the_whole_workspace() {
        for file in [
            "Cargo.toml",
            "Cargo.lock",
            ".cargo/config.toml",
            ".config/hakari.toml",
            "clippy.toml",
            "deny.toml",
        ] {
            assert_eq!(scope(&["docs/plan.md", file]), Scope::Workspace, "{file}");
        }
        assert_eq!(scope(&["rust-toolchain.toml"]), Scope::Workspace);
        assert_eq!(scope(&[".github/workflows/ci.yml"]), Scope::Workspace);
    }

    #[test]
    fn the_crate_graph_document_is_read_by_the_xtask_tests() {
        assert_eq!(
            scope(&["docs/architecture/crate-graph.md", "docs/plan.md"]),
            packages(&["xtask"])
        );
        assert_eq!(scope(&["docs/architecture/other.md"]), packages(&[]));
    }

    #[test]
    fn documentation_alone_needs_nothing() {
        assert_eq!(
            scope(&["docs/plan.md", "AGENTS.md", "README.md", "LICENSE"]),
            packages(&[])
        );
        assert_eq!(scope(&[]), packages(&[]));
    }
}

mod deps_check {
    use super::metadata;
    use xtask::deps_check::{
        self, LintTable, Lints, check_files, check_metadata, check_own_lints, check_workspace_lints, manifest_lints,
        workspace_lints,
    };

    fn errors(rel: &str) -> Vec<String> {
        check_metadata(&metadata(rel, "deps/ws"))
    }

    /// Exactly one error, containing every fragment.
    fn assert_one(errors: &[String], fragments: &[&str]) {
        assert_eq!(errors.len(), 1, "{errors:#?}");
        for fragment in fragments {
            assert!(errors[0].contains(fragment), "`{fragment}` missing in: {}", errors[0]);
        }
    }

    #[test]
    fn the_real_workspace_graph_passes() {
        assert_eq!(errors("workspace.json"), Vec::<String>::new());
    }

    #[test]
    fn an_edge_outside_the_table_is_refused() {
        assert_one(
            &errors("deps/edge-rules-net.json"),
            &["`rules -> net`", "not an allowed edge", "\"content\""],
        );
    }

    #[test]
    fn testkit_only_as_a_dev_dependency() {
        assert_one(
            &errors("deps/edge-dev-testkit.json"),
            &["`world -> testkit`", "only as a dev-dependency"],
        );
    }

    #[test]
    fn a_system_never_depends_on_another_system() {
        assert_one(
            &errors("deps/system-to-system.json"),
            &["`system-canary -> system-other`", "another system"],
        );
    }

    #[test]
    fn a_system_never_depends_on_net_persistence_tokio_or_sqlx() {
        let errors = errors("deps/system-forbidden.json");
        assert_eq!(errors.len(), 2, "{errors:#?}");
        assert!(errors[0].contains("`system-canary -> net`") && errors[0].contains("`tokio` or `sqlx`"));
        assert!(errors[1].contains("`system-canary -> tokio` (dev)"));
    }

    #[test]
    fn strict_crates_use_only_allowlisted_external_crates() {
        // `net -> serde` in the same fixture is fine: `net` is relaxed.
        assert_one(
            &errors("deps/strict-external.json"),
            &["`rules -> serde`", "strict crate", "EXTERNAL_ALLOWED"],
        );
    }

    #[test]
    fn sqlx_only_in_persistence() {
        // `persistence -> sqlx` in the same fixture is fine.
        let errors = errors("deps/sqlx-outside-persistence.json");
        assert_eq!(errors.len(), 2, "{errors:#?}");
        assert!(errors[0].contains("`net -> sqlx`") && errors[0].contains("only in `persistence`"));
        assert!(errors[1].contains("`testkit -> sqlx-postgres` (dev)"));
    }

    #[test]
    fn workspace_hack_may_carry_sqlx() {
        // `persistence -> sqlx`, and `cargo hakari` unifies `sqlx-core` and `sqlx-postgres` into `workspace-hack`.
        assert_eq!(errors("deps/hack-sqlx.json"), Vec::<String>::new());
    }

    #[test]
    fn game_has_a_normal_dependency_on_every_system() {
        // `game -> system-canary` is only a dev-dependency there, and `system-other` is missing.
        let errors = errors("deps/game-missing-system.json");
        assert_eq!(errors.len(), 2, "{errors:#?}");
        assert!(errors[0].contains("no normal, non-optional dependency on `system-canary`"));
        assert!(errors[1].contains("no normal, non-optional dependency on `system-other`"));
    }

    #[test]
    fn game_depends_on_every_system_without_a_feature() {
        // `game -> system-canary` is `optional = true`: the default build has no canary.
        assert_one(
            &errors("deps/game-optional-system.json"),
            &["no normal, non-optional dependency on `system-canary`"],
        );
    }

    #[test]
    fn game_depends_on_every_system_on_every_target() {
        // `game -> system-canary` only under `cfg(windows)`: the Linux build has no canary.
        assert_one(
            &errors("deps/game-target-system.json"),
            &["no normal, non-optional dependency on `system-canary` for every target"],
        );
    }

    #[test]
    fn proto_and_xtask_stay_out_of_the_workspace_hack() {
        let errors = errors("deps/hack-excluded.json");
        assert_eq!(errors.len(), 2, "{errors:#?}");
        assert!(errors[0].contains("`proto -> workspace-hack`") && errors[0].contains(".config/hakari.toml"));
        assert!(errors[1].contains("`xtask -> workspace-hack` (build)"));
    }

    #[test]
    fn every_member_is_unpublished_and_mit() {
        let errors = errors("deps/publish-licence.json");
        assert_eq!(errors.len(), 2, "{errors:#?}");
        assert!(errors[0].contains("`effects` has licence Some(\"Apache-2.0\")"));
        assert!(errors[1].contains("`ids` can be published"));
    }

    #[test]
    fn a_member_without_a_policy_is_refused() {
        assert_one(
            &errors("deps/unknown-member.json"),
            &["`extra` has no policy", "crate-graph.md"],
        );
    }

    #[test]
    fn the_root_clippy_toml_must_exist() {
        // The same workspace without its root clippy.toml: strict crates would run without any ban.
        let mut meta = metadata("deps/files-ok.json", "deps/ws");
        meta.workspace_root = super::fixture("deps/ws-no-root-clippy");
        let errors = check_files(&meta);
        assert!(
            errors.iter().any(|e| e.contains("the root clippy.toml is missing")),
            "{errors:#?}"
        );
    }

    #[test]
    fn the_root_clippy_toml_keeps_the_essential_bans() {
        use xtask::deps_check::check_root_clippy;
        let check = |rel: &str| check_root_clippy(&super::read(&format!("deps/clippy/{rel}")));
        assert_eq!(check("complete.toml"), Vec::<String>::new());
        assert_eq!(
            check_root_clippy(&super::read("deps/ws/clippy.toml")),
            Vec::<String>::new()
        );

        // Commented out: the words are still in the file, which the old substring check accepted.
        assert_one(&check("commented-out.toml"), &["has no `disallowed-methods` list"]);

        let emptied = check("emptied.toml");
        assert_eq!(emptied.len(), 2, "{emptied:#?}");
        assert!(emptied[0].contains("`std::time::Instant::now`") && emptied[0].contains("`disallowed-methods`"));
        assert!(emptied[1].contains("`std::hash::RandomState`") && emptied[1].contains("`disallowed-types`"));

        // Only the lost entries are named; a commented-out entry or a path in a reason does not count.
        let partial = check("partial.toml");
        assert_eq!(partial.len(), 2, "{partial:#?}");
        assert!(
            partial[0].contains("no longer bans `std::thread::sleep` in `disallowed-methods`"),
            "{}",
            partial[0]
        );
        assert!(
            partial[1].contains("no longer bans `std::collections::HashSet` in `disallowed-types`"),
            "{}",
            partial[1]
        );

        // In a multiline string or under a table header, clippy does not read the lists.
        let misplaced = check("misplaced.toml");
        assert_eq!(misplaced.len(), 2, "{misplaced:#?}");
        assert!(
            misplaced.iter().all(|e| e.contains("has no `disallowed-")),
            "{misplaced:#?}"
        );
    }

    #[test]
    fn the_real_root_clippy_toml_keeps_the_essential_bans() {
        let text = std::fs::read_to_string(xtask::root().join("clippy.toml")).unwrap();
        assert_eq!(xtask::deps_check::check_root_clippy(&text), Vec::<String>::new());
    }

    #[test]
    fn lint_tables_and_clippy_files_follow_the_policy() {
        assert_eq!(
            check_files(&metadata("deps/files-ok.json", "deps/ws")),
            Vec::<String>::new()
        );
        let errors = check_files(&metadata("deps/files-bad.json", "deps/ws"));
        let expected = [
            "`rules` lacks `[lints] workspace = true` (found Missing)",
            "`proto` must keep its own `[lints]` table equal to `[workspace.lints]`",
            "`world` is strict but",
            "`control` is relaxed but has no clippy.toml",
            "`system-a` is strict but",
        ];
        assert_eq!(errors.len(), expected.len(), "{errors:#?}");
        for (error, fragment) in errors.iter().zip(expected) {
            assert!(error.contains(fragment), "`{fragment}` missing in: {error}");
        }
        assert!(
            errors[4].contains("but bad/systems/clippy.toml applies"),
            "{}",
            errors[4]
        );
        // Every difference from the root table is named, not only `unsafe_code`.
        assert!(
            errors[1].ends_with(
                "missing clippy.todo = \"warn\"; rust.unsafe_code is \"allow\", expected \"deny\"; \
                 extra clippy.disallowed_methods = \"allow\""
            ),
            "{}",
            errors[1]
        );
    }

    #[test]
    fn the_workspace_keeps_unsafe_code_forbidden() {
        let deny = workspace_lints(&super::read("deps/workspace-unsafe-deny.toml"));
        let errors = check_workspace_lints(&deny);
        assert_eq!(errors.len(), 1, "{errors:#?}");
        assert!(errors[0].contains("must set `unsafe_code = \"forbid\"` (found Some(\"deny\"))"));
        assert_eq!(
            check_workspace_lints(&LintTable::new()).len(),
            1,
            "a missing level is an error"
        );
    }

    #[test]
    fn every_spelling_of_a_lint_level_is_read() {
        use xtask::deps_check::lint_level;
        for value in [
            "\"forbid\"",
            "'forbid'",
            "{level=\"forbid\",priority=0}",
            "{priority=0,level='forbid'}",
        ] {
            assert_eq!(lint_level(value), "forbid", "{value}");
        }
        let workspace = workspace_lints("[workspace.lints.rust]\nunsafe_code = { level = 'forbid', priority = 0 }\n");
        assert_eq!(check_workspace_lints(&workspace), Vec::<String>::new());
        assert_eq!(lint_level("{level=\"warn\",priority=1}"), "warn (priority 1)");
    }

    #[test]
    fn text_in_multiline_strings_is_not_a_setting() {
        let workspace = workspace_lints(&super::read("deps/workspace-multiline-strings.toml"));
        assert_eq!(
            workspace,
            [("rust.unsafe_code".to_owned(), "deny".to_owned())].into(),
            "only the real table counts"
        );
        assert_eq!(check_workspace_lints(&workspace).len(), 1, "the real `deny` is refused");
        assert_eq!(
            manifest_lints(&super::read("deps/manifest-multiline-strings.toml")),
            Lints::Workspace
        );
    }

    #[test]
    fn the_real_lint_tables_pass() {
        let read = |rel: &str| std::fs::read_to_string(xtask::root().join(rel)).unwrap();
        let workspace = workspace_lints(&read("Cargo.toml"));
        assert_eq!(workspace.get("rust.unsafe_code").map(String::as_str), Some("forbid"));
        assert_eq!(check_workspace_lints(&workspace), Vec::<String>::new());
        let proto = manifest_lints(&read("crates/proto/Cargo.toml"));
        assert_eq!(check_own_lints("proto", &proto, &workspace), None);
    }

    #[test]
    fn manifest_lints_are_read_line_by_line() {
        let own = |entries: &[(&str, &str)]| {
            Lints::Own(
                entries
                    .iter()
                    .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                    .collect(),
            )
        };
        assert_eq!(
            manifest_lints("[package]\nname = \"a\"\n\n[lints]\nworkspace = true\n"),
            Lints::Workspace
        );
        assert_eq!(
            manifest_lints("[lints]  # shared\nworkspace = true # yes\n"),
            Lints::Workspace
        );
        assert_eq!(manifest_lints("lints = { workspace = true }\n"), Lints::Workspace);
        assert_eq!(manifest_lints("lints.workspace = true\n"), Lints::Workspace);
        assert_eq!(manifest_lints("[lints]\nworkspace = false\n"), Lints::Missing);
        assert_eq!(
            manifest_lints("[package]\n# [lints]\n# workspace = true\n"),
            Lints::Missing
        );
        assert_eq!(
            manifest_lints("[lints.rust]\nunsafe_code = \"deny\"\n[lints.clippy]\ntodo = \"warn\"\n"),
            own(&[("rust.unsafe_code", "deny"), ("clippy.todo", "warn")])
        );
        assert_eq!(
            manifest_lints("[lints]\nworkspace = true\n[lints.rust]\nunsafe_code = \"allow\"\n"),
            own(&[("rust.unsafe_code", "allow")])
        );
        assert_eq!(
            manifest_lints("[lints]\nclippy.todo = { level = \"warn\", priority = 1 }\n"),
            own(&[("clippy.todo", "warn (priority 1)")])
        );
        assert_eq!(manifest_lints("[lints.rust]\n"), own(&[]), "an empty own table");
        assert_eq!(
            workspace_lints(
                "[workspace.lints.rust]\nunsafe_code = \"forbid\" # no unsafe\n[lints]\nworkspace = true\n"
            ),
            [("rust.unsafe_code".to_owned(), "forbid".to_owned())].into()
        );
    }

    #[test]
    fn every_policy_key_is_strict_or_relaxed_exactly_once() {
        for (key, _) in deps_check::EDGES
            .iter()
            .chain([&(deps_check::HACK, deps_check::Allowed::Only(&[]))])
        {
            let count = [deps_check::STRICT, deps_check::RELAXED]
                .iter()
                .filter(|l| l.contains(key))
                .count();
            assert_eq!(count, 1, "{key}");
        }
    }

    /// The policy table and `docs/architecture/crate-graph.md` must say the same thing.
    mod matches_the_document {
        use std::collections::BTreeSet;
        use xtask::deps_check::{EDGES, RELAXED, STRICT, SYSTEMS, allowed};

        fn document() -> String {
            std::fs::read_to_string(xtask::root().join("docs/architecture/crate-graph.md")).unwrap()
        }

        /// The backticked names of a table cell, ignoring parenthesised remarks.
        fn names(cell: &str) -> BTreeSet<String> {
            let mut text = String::new();
            let mut depth = 0;
            for c in cell.chars() {
                match c {
                    '(' => depth += 1,
                    ')' => depth -= 1,
                    _ if depth == 0 => text.push(c),
                    _ => {}
                }
            }
            text.split('`').skip(1).step_by(2).map(str::to_owned).collect()
        }

        fn rows<'a>(doc: &'a str, heading: &str) -> Vec<Vec<&'a str>> {
            let section = doc.split(heading).nth(1).unwrap().split("\n## ").next().unwrap();
            section
                .lines()
                .filter(|l| l.starts_with("| ") && !l.starts_with("| Crate") && !l.starts_with("| Level"))
                .map(|l| l.split('|').map(str::trim).collect())
                .collect()
        }

        #[test]
        fn allowed_edges() {
            let doc = document();
            let binary_line = doc.lines().find(|l| l.contains("are binaries")).unwrap();
            let binaries = names(binary_line);
            let is_binary = |key: &str| {
                binaries
                    .iter()
                    .any(|b| b == key || b.strip_suffix('*').is_some_and(|p| key.starts_with(p)))
            };
            let mut above: Vec<String> = Vec::new();
            let mut keys = Vec::new();
            for row in rows(&doc, "## Allowed normal dependencies") {
                let key = row[1].trim_matches('`').to_owned();
                let cell = row[2];
                let documented: BTreeSet<String> = if cell.contains("every library crate above") {
                    let mut libs: BTreeSet<String> = above
                        .iter()
                        .filter(|k| *k != SYSTEMS && !is_binary(k))
                        .cloned()
                        .collect();
                    if cell.contains("every** system") {
                        libs.insert(SYSTEMS.to_owned());
                    }
                    libs
                } else {
                    names(cell)
                };
                let policy: BTreeSet<String> = allowed(&key).into_iter().map(str::to_owned).collect();
                assert_eq!(policy, documented, "allowed edges of `{key}`");
                above.push(key.clone());
                keys.push(key);
            }
            let policy_keys: Vec<String> = EDGES.iter().map(|(k, _)| (*k).to_owned()).collect();
            assert_eq!(policy_keys, keys, "the rows, in order");
        }

        #[test]
        fn strict_and_relaxed_crates() {
            let doc = document();
            let rows = rows(&doc, "## Lint policy");
            let level = |name: &str| names(rows.iter().find(|r| r[1] == name).unwrap()[2]);
            let strict: BTreeSet<String> = STRICT.iter().map(|s| (*s).to_owned()).collect();
            let relaxed: BTreeSet<String> = RELAXED.iter().map(|s| (*s).to_owned()).collect();
            assert_eq!(strict, level("**Strict**"));
            assert_eq!(relaxed, level("**Relaxed**"));
        }
    }
}

mod council {
    use super::{read, set};
    use xtask::council::{check_evidence, count_lines, generated_paths, is_excluded, numstat_path};

    #[test]
    fn a_moved_file_counts_only_its_changes() {
        assert_eq!(numstat_path("xtask/src/{old.rs => new.rs}"), "xtask/src/new.rs");
        assert_eq!(numstat_path("{a => b}/fixtures/x.json"), "b/fixtures/x.json");
        assert_eq!(numstat_path("crates/{a => }/lib.rs"), "crates/lib.rs");
        assert_eq!(numstat_path("old.rs => new.rs"), "new.rs");
        assert_eq!(numstat_path("plain.rs"), "plain.rs");
        // A pure move reports 0 0; a move into fixtures/ is excluded by its new path.
        let numstat = "0\t0\tsrc/{a.rs => b.rs}\n5\t0\t{src => tests/fixtures}/c.json\n";
        assert_eq!(count_lines(numstat, &Default::default()), 0);
    }

    #[test]
    fn generated_files_are_set_or_true() {
        let generated = generated_paths(&read("council/check-attr.txt"));
        assert_eq!(generated, set(&["crates/packets/src/generated.rs"]));
    }

    #[test]
    fn counts_reviewed_lines_only() {
        let generated = generated_paths(&read("council/check-attr.txt"));
        // council.rs 123 + fixtures.rs 10 (a file name, not a fixtures/ folder) + the spec 8; the binary file has none.
        assert_eq!(count_lines(&read("council/numstat.txt"), &generated), 141);
    }

    fn evidence(commit: &str, check: &str) -> String {
        format!("### Evidence\n- Commit: {commit}   Branch: feature/x\n- xtask check: {check} (1.0s): fmt 0.1s\n")
    }

    #[test]
    fn evidence_must_come_from_the_reviewed_head_clean_and_passing() {
        let head = "a1b2c3";
        assert_eq!(check_evidence(&evidence(head, "pass"), head), Ok(()));
        let other = check_evidence(&evidence("ffff00", "pass"), head).unwrap_err();
        assert!(
            other.contains("for commit ffff00, not the reviewed head a1b2c3"),
            "{other}"
        );
        let dirty = check_evidence(&evidence("a1b2c3 (plus uncommitted changes)", "pass"), head).unwrap_err();
        assert!(dirty.contains("uncommitted changes"), "{dirty}");
        let failed = check_evidence(&evidence(head, "fail"), head).unwrap_err();
        assert!(failed.contains("failing"), "{failed}");
        assert!(check_evidence("### Evidence\n", head).is_err(), "no commit line");
    }

    #[test]
    fn exclusions() {
        let none = set(&[]);
        assert!(is_excluded("Cargo.lock", &none));
        assert!(is_excluded("tools/x/Cargo.lock", &none));
        assert!(is_excluded("crates/a/tests/fixtures/b/c.json", &none));
        assert!(!is_excluded("crates/a/src/fixtures", &none), "a file named fixtures");
        assert!(!is_excluded("crates/a/Cargo.lock.md", &none));
    }
}

mod buildtime {
    use xtask::buildtime::{
        CacheCounts, Measurements, SCRATCH_PREFIX, Times, budget_for, cross_worktree_problem, over_budget,
        remove_stale_scratch, system_probe,
    };
    use xtask::verify::build_time_line;

    fn times(entries: &[(&str, f64)]) -> Times {
        entries.iter().map(|(k, v)| ((*k).to_owned(), *v)).collect()
    }

    #[test]
    fn budgets_are_one_and_a_half_times_rounded_up() {
        assert_eq!(budget_for(0.4), 1.0);
        assert_eq!(budget_for(2.0), 3.0);
        assert_eq!(budget_for(10.1), 16.0);
    }

    #[test]
    fn sccache_counts_add_up_every_language() {
        let json = r#"{"stats":{"cache_hits":{"counts":{"Rust":12,"C/C++":3},"adv_counts":{}},
            "cache_misses":{"counts":{"Rust":2},"adv_counts":{}}},"version":"0.20.1"}"#;
        let counts = CacheCounts::parse(json).unwrap();
        assert_eq!(counts, CacheCounts { hits: 15, misses: 2 });
        assert_eq!(CacheCounts::parse(r#"{"stats":{}}"#), None);
    }

    #[test]
    fn a_second_worktree_without_hits_fails() {
        let counts = |hits, misses| CacheCounts { hits, misses };
        assert_eq!(cross_worktree_problem(Some(&counts(40, 5))), None);
        let none = cross_worktree_problem(Some(&counts(0, 45))).unwrap();
        assert!(none.contains("no hits (45 misses)"), "{none}");
        assert!(cross_worktree_problem(None).unwrap().contains("not measured"));
    }

    #[test]
    fn exceeded_and_missing_budgets_are_reported() {
        let budgets = times(&[("a", 2.0), ("b", 5.0), ("c", 1.0)]);
        let measured = times(&[("a", 2.0), ("b", 5.1), ("extra", 99.0)]);
        let over = over_budget(&measured, &budgets);
        assert_eq!(
            over,
            ["b: 5.1s exceeds the budget of 5s", "c: not measured (budget 1s)"]
        );
    }

    #[test]
    fn the_evidence_shows_build_times_of_the_verified_commit_only() {
        let measured = Measurements {
            commit: "aaa".into(),
            times: times(&[("incremental_system", 0.84)]),
        };
        assert_eq!(
            build_time_line("aaa", Some(&measured), Some(1.0)),
            "incremental 0.8s after a one-line change in a game system (budget 1s)"
        );
        assert_eq!(
            build_time_line("bbb", Some(&measured), Some(1.0)),
            "not measured for this commit (target/buildtime.json is from aaa): run `cargo xtask buildtime` (budget 1s)"
        );
        assert_eq!(
            build_time_line("aaa", None, Some(1.5)),
            "not measured here: run `cargo xtask buildtime` (budget 1.5s)"
        );
        assert_eq!(
            build_time_line("aaa", None, None),
            "not measured here: run `cargo xtask buildtime` (no budget)"
        );
        let empty = Measurements {
            commit: "aaa".into(),
            times: Times::new(),
        };
        assert!(build_time_line("aaa", Some(&empty), None).starts_with("not measured: target/buildtime.json has no"));
    }

    #[test]
    fn the_system_probe_is_the_first_system_or_game_while_there_is_none() {
        let root = std::env::temp_dir().join(format!("nosvibe-xtask-probe-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("crates/systems/notes")).unwrap();
        assert_eq!(system_probe(&root).unwrap(), "crates/game/src/lib.rs");
        for name in ["portals", "movement"] {
            std::fs::create_dir_all(root.join(format!("crates/systems/{name}/src"))).unwrap();
            std::fs::write(root.join(format!("crates/systems/{name}/src/lib.rs")), "").unwrap();
        }
        assert_eq!(system_probe(&root).unwrap(), "crates/systems/movement/src/lib.rs");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn both_stale_worktrees_of_an_interrupted_run_are_removed() {
        let temp = std::env::temp_dir();
        let repo = temp.join(format!("nosvibe-xtask-test-{}", std::process::id()));
        // Above any Linux pid (pid_max is at most 2^22), so never a live process, and unique per test process.
        let scratch = temp.join(format!("{SCRATCH_PREFIX}{}", u32::MAX - std::process::id()));
        let _ = std::fs::remove_dir_all(&repo);
        let _ = std::fs::remove_dir_all(&scratch);
        std::fs::create_dir_all(&repo).unwrap();
        let git = |args: &[&str]| xtask::proc::git(&repo, args).unwrap();
        git(&["init", "--quiet"]);
        git(&[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "--quiet",
            "--allow-empty",
            "--message=init",
        ]);
        for name in ["a", "b"] {
            let path = scratch.join(name);
            git(&[
                "worktree",
                "add",
                "--detach",
                "--quiet",
                &path.to_string_lossy(),
                "HEAD",
            ]);
        }

        let result = remove_stale_scratch(&repo);
        let worktrees = git(&["worktree", "list", "--porcelain"]);
        let scratch_left = scratch.exists();
        let _ = std::fs::remove_dir_all(&repo);
        let _ = std::fs::remove_dir_all(&scratch);
        result.unwrap();
        assert_eq!(
            worktrees.lines().filter(|l| l.starts_with("worktree ")).count(),
            1,
            "{worktrees}"
        );
        assert!(!scratch_left, "{} is left", scratch.display());
    }
}

mod scenarios {
    use xtask::scenarios::{Outcome, outcome, parse_report};
    use xtask::verify::not_verified;

    #[test]
    fn the_runner_s_report_gives_the_evidence_lines() {
        let all = parse_report("mode simulator\npass presence/a\npass presence/b\n");
        assert!(all.passed());
        assert_eq!(all.evidence(), "2/2 (presence/a, presence/b)");
        let some = parse_report("mode live\npass presence/a\nfail presence/b no `in` packet within 5000 ms\n");
        assert!(!some.passed());
        assert_eq!(some.evidence(), "1/2 (failed: presence/b)");
        let none = parse_report("mode live\nerror the scratch database (postgres): refused\n");
        assert_eq!(none.evidence(), "not run: the scratch database (postgres): refused");
        assert!(!parse_report("mode simulator\n").passed(), "no scenario is no evidence");
        assert_eq!(not_verified(&all, &all), "nothing the ladder covers");
        assert_eq!(
            not_verified(&all, &none),
            "scenarios, live (not run: the scratch database (postgres): refused)"
        );
        assert_eq!(
            Outcome::Ran {
                passed: vec![],
                failed: vec![]
            }
            .evidence(),
            "0/0 (none found)"
        );
    }

    /// A rung passes only when its report passes and its runner exited 0: a scratch server that does not stop, or a
    /// database that is not dropped, fails the rung even after every scenario passed.
    #[test]
    fn a_rung_needs_a_passing_report_and_a_clean_exit() {
        let passes = "mode live\npass presence/a\n";
        assert!(outcome(Some(passes), Ok(())).passed());
        let failed_exit = outcome(Some(passes), Err("`cargo run` failed (exit status: 1)".into()));
        assert!(!failed_exit.passed());
        assert_eq!(
            failed_exit.evidence(),
            "not run: the runner failed although its report lists only passes: `cargo run` failed (exit status: 1)"
        );
        let teardown = "mode live\npass presence/a\nerror the scratch server did not stop cleanly\n";
        let teardown = outcome(Some(teardown), Err("exit status: 2".into()));
        assert_eq!(
            teardown.evidence(),
            "not run: the scratch server did not stop cleanly (after 1 of 1 scenarios passed)"
        );
        assert!(!outcome(None, Ok(())).passed());
        let failed = outcome(Some("mode live\nfail presence/a why\n"), Err("exit status: 1".into()));
        assert_eq!(failed.evidence(), "0/1 (failed: presence/a)");
    }
}

/// `xtask mem` and `xtask bench`: the measurements read from their folder and set beside the budgets.
mod measure {
    use xtask::buildtime::Times;
    use xtask::measure::{missing, over_budget, read_measurements, table};

    fn budgets() -> Times {
        [("player_entity_bytes", 264.0), ("inbound_packet_allocations", 0.0)]
            .into_iter()
            .map(|(name, value)| (name.to_owned(), value))
            .collect()
    }

    #[test]
    fn measurements_are_read_from_one_file_each() {
        let dir = std::env::temp_dir().join(format!("xtask-measure-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("player_entity_bytes"), "176\n").unwrap();
        std::fs::write(dir.join("inbound_packet_allocations"), "0.001\n").unwrap();
        std::fs::write(dir.join("garbage"), "not a number").unwrap();
        let measured = read_measurements(&dir);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(
            measured,
            [
                ("inbound_packet_allocations".to_owned(), 0.001),
                ("player_entity_bytes".to_owned(), 176.0)
            ]
        );
        // A zero budget allows nothing: one allocation in a thousand packets is over.
        assert_eq!(
            over_budget(&measured, &budgets()),
            ["inbound_packet_allocations: 0.001 exceeds its budget of 0"]
        );
        let shown = table(&measured, &budgets());
        assert!(shown.contains("OVER") && shown.contains("ok"), "{shown}");
        assert_eq!(
            missing(&["player_entity_bytes", "step_p99_ns"], &measured),
            ["step_p99_ns"]
        );
    }

    /// Council K12: a measurement `xtask mem` or `xtask bench` requires must have a budget, or the command fails
    /// before it runs; the committed file has one for each.
    #[test]
    fn every_required_measurement_has_a_budget() {
        use xtask::measure::{required, unbudgeted};
        let mut without = budgets();
        without.remove("player_entity_bytes");
        assert_eq!(
            unbudgeted(["player_entity_bytes", "inbound_packet_allocations"], &without),
            ["player_entity_bytes"]
        );
        let runtime = xtask::buildtime::load_section(&xtask::root(), "runtime").unwrap();
        for walking in [
            "walk_allocations",
            "walk_dispatch_ns",
            "walk_dispatch_instructions",
            "step_p99_ns",
            "equip_allocations",
            "equip_dispatch_ns",
            "equip_dispatch_instructions",
            "stat_recompute_allocations",
            "stat_recompute_ns",
            "stat_sheet_bytes",
        ] {
            assert!(required().contains(&walking), "{walking}");
        }
        assert_eq!(unbudgeted(required(), &runtime), Vec::<&str>::new());
    }

    #[test]
    fn a_measurement_without_a_budget_is_only_reported() {
        let measured = vec![("swarm_actions".to_owned(), 2000.0)];
        assert!(over_budget(&measured, &budgets()).is_empty());
        assert!(table(&measured, &budgets()).contains("reported only"));
    }

    #[test]
    fn the_budgets_file_has_both_sections() {
        let root = xtask::root();
        assert!(
            xtask::buildtime::load_budgets(&root)
                .unwrap()
                .contains_key("incremental_system")
        );
        let runtime = xtask::buildtime::load_section(&root, "runtime").unwrap();
        assert_eq!(runtime.get("inbound_packet_allocations"), Some(&0.0));
        assert!(runtime.contains_key("packet_dispatch_instructions"));
        assert!(xtask::buildtime::load_section(&root, "nothing").is_err());
    }

    #[test]
    fn each_benchmark_s_instruction_count_is_read_from_the_report() {
        use xtask::measure::instruction_counts;
        let report = "dispatch::dispatch::packet_dispatch walk_shaped:warm_shard()\n  \
                      Instructions:                        4321|N/A             (*********)\n  \
                      L1 Hits:                             5000|N/A             (*********)\n\
                      dispatch::dispatch::walk_dispatch accepted:warm_walks()\n  \
                      Instructions:                        6045|6000            (+0.750%)\n  \
                      L1 Hits:                             8791|N/A             (*********)\n";
        assert_eq!(
            instruction_counts(report),
            [("packet_dispatch".to_owned(), 4321), ("walk_dispatch".to_owned(), 6045)]
        );
        // A count with no benchmark line before it names nothing.
        assert!(instruction_counts("  Instructions: 12|10 (+20%)").is_empty());
        assert!(instruction_counts("nothing here").is_empty());
    }

    /// The gates a command cannot measure here are listed, never left out silently.
    #[test]
    fn the_unmeasured_gates_are_named() {
        use xtask::measure::{Command, not_measured};
        let mem = not_measured(Command::Mem, false);
        assert!(mem.iter().any(|gate| gate.contains("full_content_start_ms")), "{mem:?}");
        assert!(
            !not_measured(Command::Mem, true)
                .iter()
                .any(|gate| gate.contains("full_content")),
            "a checkout set measures it"
        );
        assert!(
            not_measured(Command::Bench, false).is_empty(),
            "batch B measures the walking budgets"
        );
    }
}
