//! The parts of `cargo metadata --no-deps` that `deps-check` and `--affected` read. Without `--no-deps`, `packages`
//! would also hold every external crate; with it, it holds exactly the workspace members.

use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Deserialize)]
pub struct Metadata {
    pub packages: Vec<Package>,
    pub workspace_root: PathBuf,
    /// Where cargo builds (`CARGO_TARGET_DIR` or `target/`); empty in fixtures that leave it out.
    #[serde(default)]
    pub target_directory: PathBuf,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Package {
    pub name: String,
    pub manifest_path: PathBuf,
    pub license: Option<String>,
    /// `Some([])` for `publish = false`; `None` when publishing is allowed anywhere.
    pub publish: Option<Vec<String>>,
    pub dependencies: Vec<Dependency>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Dependency {
    /// The package name (not the rename).
    pub name: String,
    /// `None` for a normal dependency, else `"dev"` or `"build"`.
    pub kind: Option<String>,
    /// `optional = true`: only built when a feature enables it.
    #[serde(default)]
    pub optional: bool,
    /// A `[target.'cfg(..)'.dependencies]` condition; `None` when the dependency applies on every platform.
    #[serde(default)]
    pub target: Option<String>,
}

impl Metadata {
    /// Runs `cargo metadata --no-deps` in `root` (no build, so no build slot is needed).
    pub fn load(root: &Path) -> crate::Result<Self> {
        let json = crate::proc::output(crate::proc::cargo(root).args(["metadata", "--no-deps", "--format-version=1"]))?;
        Self::parse(&json)
    }

    pub fn parse(json: &str) -> crate::Result<Self> {
        serde_json::from_str(json).map_err(|e| format!("reading cargo metadata: {e}"))
    }

    pub fn is_member(&self, name: &str) -> bool {
        self.packages.iter().any(|p| p.name == name)
    }

    /// Every member with the members it depends on (all kinds), by name.
    pub fn internal_edges(&self) -> BTreeMap<&str, BTreeSet<&str>> {
        let members: BTreeSet<&str> = self.packages.iter().map(|p| p.name.as_str()).collect();
        self.packages
            .iter()
            .map(|p| {
                let deps = p
                    .dependencies
                    .iter()
                    .map(|d| d.name.as_str())
                    .filter(|n| members.contains(n))
                    .collect();
                (p.name.as_str(), deps)
            })
            .collect()
    }
}

impl Package {
    /// The directory holding the manifest.
    pub fn dir(&self) -> &Path {
        self.manifest_path.parent().unwrap_or(Path::new(""))
    }
}
