//! The API's type definitions (`scenarios/api.d.luau`, for an editor's Luau language server) and its document
//! (`docs/spec/toolkit/scenario-api.md`), written from the registration table ([`crate::api`], [`crate::shapes`]).
//! `scenario api` writes both; `scenario api --check` and a test fail when the committed files are not current.

use crate::api::{FIELDS, FUNCTIONS, Function, METHODS, Method, Param, TYPES};
use crate::shapes::{FieldKind, SHAPES};
use std::fmt::Write;
use std::path::Path;

/// The type definitions' file, from the workspace root.
pub const DEFINITIONS: &str = "scenarios/api.d.luau";
/// The API document, from the workspace root.
pub const DOCUMENT: &str = "docs/spec/toolkit/scenario-api.md";

fn params(params: &[Param]) -> String {
    params
        .iter()
        .map(|p| format!("{}: {}", p.name, p.ty))
        .collect::<Vec<_>>()
        .join(", ")
}

fn signature(name: &str, list: &[Param], returns: Option<&str>) -> String {
    match returns {
        Some(ty) => format!("{name}({}): {ty}", params(list)),
        None => format!("{name}({})", params(list)),
    }
}

/// `api.d.luau`: every type, the `Client` class, the global functions and the namespaces.
#[must_use]
pub fn definitions() -> String {
    let mut out = String::new();
    out.push_str(
        "-- The scenario API's types (docs/spec/toolkit/scenarios.md), for a Luau language server's definitions.\n\
         -- Generated from the runner's registration table by `cargo run -p scenario -- api`: do not edit.\n\n",
    );
    for ty in TYPES {
        let _ = writeln!(out, "-- {}\ntype {} = {}\n", ty.summary, ty.name, ty.body);
    }
    for shape in SHAPES {
        let fields: Vec<String> = shape
            .fields
            .iter()
            .map(|field| format!("{}: {}", field.name, field.kind.luau()))
            .collect();
        let _ = writeln!(
            out,
            "-- `{}`: {}\ntype {} = Packet & {}\n",
            shape.header,
            shape.summary,
            shape.type_name,
            if fields.is_empty() {
                "{}".to_owned()
            } else {
                format!("{{ {} }}", fields.join(", "))
            }
        );
    }
    out.push_str("declare class Client\n");
    for field in FIELDS {
        let _ = writeln!(out, "    {}: {}", field.name, field.ty);
    }
    for method in METHODS {
        let mut list = vec![Param {
            name: "self",
            ty: "Client",
        }];
        list.extend_from_slice(method.params);
        let _ = writeln!(out, "    function {}", signature(method.name, &list, method.returns));
    }
    out.push_str("end\n\n");
    let mut namespaces: Vec<&str> = Vec::new();
    for function in FUNCTIONS {
        match function.name.split_once('.') {
            None => {
                let _ = writeln!(
                    out,
                    "declare function {}",
                    signature(function.name, function.params, function.returns)
                );
            }
            Some((namespace, _)) if !namespaces.contains(&namespace) => namespaces.push(namespace),
            Some(_) => {}
        }
    }
    for namespace in namespaces {
        let _ = writeln!(out, "\ndeclare {namespace}: {{");
        for function in FUNCTIONS
            .iter()
            .filter(|f| f.name.split_once('.').map(|(n, _)| n) == Some(namespace))
        {
            let name = function.name.split_once('.').map_or(function.name, |(_, name)| name);
            let returns = function.returns.unwrap_or("()");
            let _ = writeln!(out, "    {name}: ({}) -> {returns},", params(function.params));
        }
        out.push_str("}\n");
    }
    out
}

fn function_entry(out: &mut String, function: &Function) {
    let _ = writeln!(
        out,
        "- `{}`: {}",
        signature(function.name, function.params, function.returns),
        function.summary
    );
}

fn method_entry(out: &mut String, method: &Method) {
    let name = format!("client:{}", method.name);
    let _ = writeln!(
        out,
        "- `{}`: {}",
        signature(&name, method.params, method.returns),
        method.summary
    );
}

/// `scenario-api.md`: the same table as a document.
#[must_use]
pub fn document() -> String {
    let mut out = String::new();
    out.push_str(
        "# The scenario API\n\n\
         <!-- Generated from the runner's registration table (crates/scenario/src/api.rs, shapes.rs) by \
         `cargo run -p scenario -- api`: do not edit. -->\n\n\
         What a scenario script calls, in both modes. How scenarios run, their transcripts and how determinism is \
         kept: [`scenarios.md`](scenarios.md). The types are also in `scenarios/api.d.luau` for an editor.\n\n\
         ## Functions\n\n",
    );
    for function in FUNCTIONS.iter().filter(|f| !f.name.contains('.')) {
        function_entry(&mut out, function);
    }
    let mut namespaces: Vec<&str> = FUNCTIONS
        .iter()
        .filter_map(|f| f.name.split_once('.').map(|(n, _)| n))
        .collect();
    namespaces.dedup();
    for namespace in namespaces {
        let _ = writeln!(out, "\n## `{namespace}`\n");
        for function in FUNCTIONS
            .iter()
            .filter(|f| f.name.split_once('.').map(|(n, _)| n) == Some(namespace))
        {
            function_entry(&mut out, function);
        }
    }
    out.push_str("\n## `Client`\n\nWhat `quick_login` and `login` return.\n\n");
    for field in FIELDS {
        let _ = writeln!(out, "- `client.{}: {}`: {}", field.name, field.ty, field.summary);
    }
    for method in METHODS {
        method_entry(&mut out, method);
    }
    out.push_str("\n## Types\n\n");
    for ty in TYPES {
        let _ = writeln!(out, "- `{} = {}`: {}", ty.name, ty.body, ty.summary);
    }
    out.push_str(
        "\n## Packet shapes\n\n\
         A received packet whose header has a shape also has its words by name, in order, as the packet's type in \
         `packets` names them (an entity is two words, `kind` and `id`; flags are booleans). A line that does not \
         fit its shape fails the script.\n\n\
         | Header | Type | Fields | What |\n|---|---|---|---|\n",
    );
    for shape in SHAPES {
        let header = match shape.layout {
            Some(layout) => format!("`{} {layout}`", shape.header),
            None => format!("`{}`", shape.header),
        };
        let fields: Vec<String> = shape
            .fields
            .iter()
            .map(|f| match f.kind {
                FieldKind::Integer => format!("`{}`", f.name),
                FieldKind::Bool => format!("`{}`?", f.name),
                FieldKind::Word => format!("`{}`\"", f.name),
                FieldKind::Rest => format!("`{}`…", f.name),
            })
            .collect();
        let fields = if fields.is_empty() {
            "none".to_owned()
        } else {
            fields.join(" ")
        };
        let _ = writeln!(
            out,
            "| {header} | `{}` | {fields} | {} |",
            shape.type_name, shape.summary
        );
    }
    out.push_str(
        "\nFields: plain a number, `?` a flag (boolean), `\"` a word (string), `…` the rest of the line (string).\n",
    );
    out
}

/// Writes both files under `root` (the workspace).
///
/// # Errors
/// The file system's error.
pub fn write(root: &Path) -> std::io::Result<()> {
    std::fs::write(root.join(DEFINITIONS), definitions())?;
    std::fs::write(root.join(DOCUMENT), document())
}

/// The files under `root` that are not what the table writes.
#[must_use]
pub fn stale(root: &Path) -> Vec<&'static str> {
    [(DEFINITIONS, definitions()), (DOCUMENT, document())]
        .into_iter()
        .filter(|(path, text)| std::fs::read_to_string(root.join(path)).ok().as_deref() != Some(text.as_str()))
        .map(|(path, _)| path)
        .collect()
}
