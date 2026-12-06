//! `importer reference-data`, Phase 7: the NPC placements' shops into `shops/<map>.toml` and the recipe lists into
//! `recipes.toml` (decision D134 of `docs/plan/phase-7.md`; `docs/spec/content/import.md` §18). Converted once (D69's
//! rule), then ours.
//!
//! A shop is the `item_shop` or `skill_shop` mapping of an NPC placement (`systems/map_npc_placement/`): `name`,
//! `menu_type`, `shop_type` (the sign) and `tabs`, each `shop_tab_id` (0 when absent) and `items` (`item_vnum` and an
//! optional `price`, or `skill_vnum`). It follows its NPC: a placement left out leaves its shop out, a renumbered one
//! takes its shop along. A recipe list (`systems/recipes/*.yaml`) is `recipes`, each `item_vnum`, `quantity`,
//! `producer_map_npc_id` or `producer_item_vnum`, and `items` (`item_vnum`, `quantity`). Rows the content would refuse
//! are left out and listed in the report, never written.

use crate::reference::{LeftOut, Notes};
use crate::upgrades::yaml::Node;
use content::{Content, Material, RecipeDoc, RecipesDoc, ShopDoc, ShopItemDoc, ShopTabDoc};
use ids::{ItemVnum, SkillVnum};
use std::collections::BTreeMap;
use std::fmt::Write as _;

/// The recipe lists' folder.
pub const RECIPES: &str = "systems/recipes";

/// The shop of an NPC placement's entry, its rows checked against the content (`npc` is set by the caller once the
/// placement has its number). `None` when it has none, or none left.
pub(crate) fn shop(entry: &Node, content: &Content, row: &str, notes: &mut Notes) -> Option<ShopDoc> {
    let what = "shops";
    let (items, skills) = (entry.get("item_shop"), entry.get("skill_shop"));
    // A placement with both keeps its skills: the client opens one window (`n_run` of the dialog) and the reference
    // server reads the skill shop first.
    if items.is_some() && skills.is_some() {
        notes.leave(what, LeftOut::BothShops, row.to_owned());
    }
    let node = skills.or(items)?;
    let skill_shop = skills.is_some();
    let int = |key: &str| node.get(key).and_then(Node::int);
    let mut shop = ShopDoc {
        npc: 0,
        name: node.get("name").and_then(Node::text).unwrap_or_default().to_owned(),
        menu: int("menu_type").and_then(|value| u8::try_from(value).ok()).unwrap_or(0),
        sign: int("shop_type").and_then(|value| u8::try_from(value).ok()).unwrap_or(0),
        tab: Vec::new(),
    };
    for tab in node.get("tabs").map(Node::items).unwrap_or_default() {
        let number = tab
            .get("shop_tab_id")
            .and_then(Node::int)
            .and_then(|value| u8::try_from(value).ok())
            .unwrap_or(0);
        let mut doc = ShopTabDoc {
            tab: number,
            ..ShopTabDoc::default()
        };
        for item in tab.get("items").map(Node::items).unwrap_or_default() {
            let int = |key: &str| item.get(key).and_then(Node::int);
            if skill_shop {
                match int("skill_vnum").and_then(|skill| u16::try_from(skill).ok()) {
                    Some(skill) if content.skill(SkillVnum::new(skill)).is_some() => {
                        if !doc.skills.contains(&skill) {
                            doc.skills.push(skill);
                        }
                    }
                    other => notes.leave(
                        what,
                        LeftOut::NoSkill,
                        format!("{row}: tab {number}, skill {}", shown(other.map(i64::from))),
                    ),
                }
                continue;
            }
            let vnum = int("item_vnum").and_then(|item| u32::try_from(item).ok());
            let Some(vnum) = vnum.filter(|&vnum| content.item(ItemVnum::new(vnum)).is_some()) else {
                notes.leave(
                    what,
                    LeftOut::NoItem,
                    format!("{row}: tab {number}, item {}", shown(vnum.map(i64::from))),
                );
                continue;
            };
            let price = match int("price") {
                None => None,
                Some(price) => match u64::try_from(price).ok().filter(|&price| price > 0) {
                    Some(price) => Some(price),
                    None => {
                        notes.leave(
                            what,
                            LeftOut::Price,
                            format!("{row}: tab {number}, item {vnum}, price {price}"),
                        );
                        continue;
                    }
                },
            };
            doc.items.push(ShopItemDoc {
                item: vnum,
                price,
                ..ShopItemDoc::default()
            });
        }
        if doc.items.is_empty() && doc.skills.is_empty() {
            notes.leave(what, LeftOut::EmptyTab, format!("{row}: tab {number}"));
            continue;
        }
        // A tab written twice (the reference data's tabs without a number are all tab 0) is one tab.
        match shop.tab.iter_mut().find(|known| known.tab == number) {
            Some(known) => {
                known.items.extend(doc.items);
                known.skills.extend(doc.skills);
            }
            None => shop.tab.push(doc),
        }
    }
    // A shop without a tab is a sign only: kept (the NPC shows it). One whose rows were all left out is not.
    if shop.tab.is_empty() && !node.get("tabs").map(Node::items).unwrap_or_default().is_empty() {
        notes.leave(what, LeftOut::NoRows, row.to_owned());
        return None;
    }
    Some(shop)
}

/// `shops/<map>.toml`.
#[must_use]
pub fn shops_document(map: u16, shops: &[ShopDoc]) -> String {
    let mut out = format!(
        "# The shops of map {map}'s NPCs: converted once from the reference data (importer reference-data,\n# \
         docs/spec/content/import.md §18); ours from then on. A price is the item's own unless written.\n"
    );
    for shop in shops {
        let _ = write!(
            out,
            "\n[[shop]]\nnpc = {}\nname = {}\n",
            shop.npc,
            toml::Value::String(shop.name.clone())
        );
        if shop.menu != 0 {
            let _ = writeln!(out, "menu = {}", shop.menu);
        }
        if shop.sign != 0 {
            let _ = writeln!(out, "sign = {}", shop.sign);
        }
        for tab in &shop.tab {
            let _ = write!(out, "\n[[shop.tab]]\ntab = {}\n", tab.tab);
            if !tab.items.is_empty() {
                out.push_str("items = [\n");
                for item in &tab.items {
                    match item.price {
                        Some(price) => {
                            let _ = writeln!(out, "    {{ item = {}, price = {price} }},", item.item);
                        }
                        None => {
                            let _ = writeln!(out, "    {{ item = {} }},", item.item);
                        }
                    }
                }
                out.push_str("]\n");
            }
            if !tab.skills.is_empty() {
                out.push_str("skills = [\n");
                for chunk in tab.skills.chunks(12) {
                    let line: Vec<String> = chunk.iter().map(u16::to_string).collect();
                    let _ = writeln!(out, "    {},", line.join(", "));
                }
                out.push_str("]\n");
            }
        }
    }
    out
}

/// The recipe lists, numbered from 1 in file and list order. `npcs` maps a reference placement number to the numbers
/// the conversion gave the placements that had it (more than one when maps shared it: such a producer is ambiguous and
/// left out). `None` when the folder has no list (the destination's `recipes.toml` is kept).
pub(crate) fn recipes(
    files: &dyn crate::reference::Files,
    content: &Content,
    npcs: &BTreeMap<u32, Vec<u32>>,
    notes: &mut Notes,
    errors: &mut Vec<String>,
) -> Option<RecipesDoc> {
    let what = "recipes";
    let names = match files.list(RECIPES) {
        Ok(names) => names,
        Err(error) => {
            errors.push(error);
            return None;
        }
    };
    let names: Vec<&String> = names
        .iter()
        .filter(|name| name.ends_with(".yaml") || name.ends_with(".yml"))
        .collect();
    if names.is_empty() {
        return None;
    }
    let mut doc = RecipesDoc::default();
    let mut number = 0;
    for name in names {
        let path = format!("{RECIPES}/{name}");
        let node = match files
            .read(&path)
            .and_then(|text| crate::upgrades::yaml::parse(&text).map_err(|error| format!("{path}: {error}")))
        {
            Ok(node) => node,
            Err(error) => {
                errors.push(error);
                continue;
            }
        };
        let Some(Node::Seq(list)) = node.get("recipes") else {
            errors.push(format!("{path}: no `recipes` list"));
            continue;
        };
        for entry in list {
            number += 1;
            let int = |key: &str| entry.get(key).and_then(Node::int);
            let row = format!("{name}: recipe {number}, item {}", shown(int("item_vnum")));
            let known = |vnum: Option<i64>| {
                vnum.and_then(|vnum| u32::try_from(vnum).ok())
                    .filter(|&vnum| content.item(ItemVnum::new(vnum)).is_some())
            };
            let Some(item) = known(int("item_vnum")) else {
                notes.leave(what, LeftOut::NoItem, row);
                continue;
            };
            let Some(amount) = int("quantity")
                .and_then(|amount| u16::try_from(amount).ok())
                .filter(|&amount| amount > 0)
            else {
                notes.leave(what, LeftOut::Amount, row);
                continue;
            };
            let mut materials = Vec::new();
            let mut missing = false;
            for material in entry.get("items").map(Node::items).unwrap_or_default() {
                let vnum = known(material.get("item_vnum").and_then(Node::int));
                let count = material
                    .get("quantity")
                    .and_then(Node::int)
                    .and_then(|amount| u16::try_from(amount).ok())
                    .filter(|&amount| amount > 0);
                match (vnum, count) {
                    (Some(item), Some(amount)) => materials.push(Material { item, amount }),
                    _ => missing = true,
                }
            }
            if missing || materials.is_empty() {
                notes.leave(what, LeftOut::NoMaterial, row);
                continue;
            }
            let mut recipe = RecipeDoc {
                id: number,
                item,
                amount,
                materials,
                ..RecipeDoc::default()
            };
            match (int("producer_map_npc_id"), int("producer_item_vnum")) {
                (Some(npc), None) => {
                    let placed = u32::try_from(npc).ok().and_then(|npc| npcs.get(&npc));
                    match placed.map(Vec::as_slice) {
                        Some([only]) => recipe.npc = Some(*only),
                        Some([_, _, ..]) => {
                            notes.leave(what, LeftOut::AmbiguousNpc, row);
                            continue;
                        }
                        _ => {
                            notes.leave(what, LeftOut::NpcNotPlaced, row);
                            continue;
                        }
                    }
                }
                (None, Some(producer)) => match known(Some(producer)) {
                    Some(producer) => recipe.producer_item = Some(producer),
                    None => {
                        notes.leave(what, LeftOut::NoItem, format!("{row}: producer {producer}"));
                        continue;
                    }
                },
                _ => {
                    errors.push(format!(
                        "{path}: recipe {number} has not exactly one of producer_map_npc_id and producer_item_vnum"
                    ));
                    continue;
                }
            }
            if let Node::Map(keys) = entry {
                for (key, _) in keys.iter().filter(|(key, _)| {
                    ![
                        "item_vnum",
                        "quantity",
                        "producer_map_npc_id",
                        "producer_item_vnum",
                        "items",
                    ]
                    .contains(&key.as_str())
                }) {
                    notes.field(what, key);
                }
            }
            doc.recipe.push(recipe);
        }
    }
    Some(doc)
}

/// `recipes.toml`.
#[must_use]
pub fn recipes_document(doc: &RecipesDoc) -> String {
    let mut out = String::from(
        "# The recipes: converted once from the reference data (importer reference-data, docs/spec/content/import.md\n# \
         §18); ours from then on. Numbered in the reference files' order.\n",
    );
    for recipe in &doc.recipe {
        let _ = write!(out, "\n[[recipe]]\nid = {}\nitem = {}\n", recipe.id, recipe.item);
        if recipe.amount != 1 {
            let _ = writeln!(out, "amount = {}", recipe.amount);
        }
        if let Some(npc) = recipe.npc {
            let _ = writeln!(out, "npc = {npc}");
        }
        if let Some(item) = recipe.producer_item {
            let _ = writeln!(out, "producer_item = {item}");
        }
        let materials: Vec<String> = recipe
            .materials
            .iter()
            .map(|material| format!("{{ item = {}, amount = {} }}", material.item, material.amount))
            .collect();
        let _ = writeln!(out, "materials = [{}]", materials.join(", "));
    }
    out
}

fn shown(value: Option<i64>) -> String {
    value.map_or_else(|| "?".to_owned(), |value| value.to_string())
}
