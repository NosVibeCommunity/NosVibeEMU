//! `npc.inspect`: what an NPC offers (`docs/spec/toolkit/commands.md`, `docs/spec/npcs/dialogs.md` §5).

use crate::Reads;
use content::Producer;
use game_api::{
    Access, ChatForm, CommandCall, CommandError, CommandSpec, Ctx, NpcKey, Param, ParamKind, Reach, Registrar, Role,
};
use ids::SpawnId;
use std::fmt::Write as _;

const USAGE: &str = "npc.inspect <npc>";

/// Registers `npc.inspect`.
pub fn register(r: &mut Registrar<'_>) {
    r.command(CommandSpec {
        name: "npc.inspect",
        aliases: &[],
        summary: "What an NPC placement offers, from the shard where it stands: its map instance, client ID and cell, \
                  its dialog and the runs and shop tabs its buttons send, its shop and its recipes.",
        params: const { &[Param::required("npc", ParamKind::Integer, "the NPC placement's number")] },
        access: Access {
            role: Role::GameMaster,
            changes_state: false,
        },
        reach: Reach::Find,
        chat: ChatForm::Generic,
        handler: inspect,
    });
}

/// `npc.inspect <npc>`: the first live NPC of the placement on this shard (none: `NotFound`), then the content's
/// view of it, as JSON: `{"npc":1,"map":1,"instance":…,"id":…,"vnum":2,"cell":[20,2],"dialog":100,"known":true,
/// "runs":[[14,0],…],"shopping":[1],"shop":{…,"services":[…]}|null,"recipes":[…]}` (the services: its sign's,
/// `shoptype.dat`'s, whose tabs open the service windows). `known` is whether `dialogs.toml` has the
/// dialog (a placement may name one it lacks: a warning of the content check).
fn inspect(ctx: &mut Ctx<'_>, call: CommandCall<'_>) -> Result<String, CommandError> {
    let number: u32 = call
        .args()
        .required_number("npc")
        .map_err(|_| CommandError::Usage(USAGE))?;
    let spawn = SpawnId::npc(number);
    let key = find(ctx, spawn).ok_or(CommandError::NotFound("npc"))?;
    let npc = *ctx.npc(key).ok_or(CommandError::NotFound("npc"))?;
    let view = ctx.view::<Reads>();
    let placement = view.spawn(spawn);
    let dialog_id = placement.and_then(|(_, def)| def.npc.dialog);
    let dialog = dialog_id.and_then(|id| view.dialogs().get(id));
    let mut out = String::new();
    let map = placement.map_or(0, |(map, _)| map.get());
    let cell = npc.cell();
    let _ = write!(
        out,
        "{{\"npc\":{number},\"map\":{map},\"instance\":\"{}\",\"id\":{},\"vnum\":{},\"cell\":[{},{}],\"dialog\":",
        key.instance(),
        npc.client_id().get(),
        npc.vnum.get(),
        cell.x,
        cell.y
    );
    match dialog_id {
        Some(id) => {
            let _ = write!(out, "{id}");
        }
        None => out.push_str("null"),
    }
    let _ = write!(out, ",\"known\":{},\"runs\":[", dialog.is_some());
    for (n, (kind, arg)) in dialog.map_or(&[][..], |d| &d.runs).iter().enumerate() {
        let comma = if n == 0 { "" } else { "," };
        let _ = write!(out, "{comma}[{kind},{arg}]");
    }
    out.push_str("],\"shopping\":[");
    for (n, tab) in dialog.map_or(&[][..], |d| &d.shopping).iter().enumerate() {
        let comma = if n == 0 { "" } else { "," };
        let _ = write!(out, "{comma}{tab}");
    }
    out.push_str("],\"shop\":");
    match view.shops().get(spawn) {
        Some((_, shop)) => {
            let _ = write!(
                out,
                "{{\"name\":{},\"menu\":{},\"sign\":{},\"items\":{},\"skills\":{},\"services\":[",
                json_string(&shop.name),
                shop.menu,
                shop.sign,
                shop.items.len(),
                shop.skills.len()
            );
            let services = view.dialogs().sign(shop.sign).map_or(&[][..], |sign| &sign.services);
            for (n, service) in services.iter().enumerate() {
                let comma = if n == 0 { "" } else { "," };
                let _ = write!(out, "{comma}{service}");
            }
            out.push_str("]}");
        }
        None => out.push_str("null"),
    }
    out.push_str(",\"recipes\":[");
    let recipes = view.recipes();
    let at_placement = recipes.of(Producer::Npc(spawn));
    let by_vnum = recipes.of(Producer::NpcVnum(npc.vnum));
    for (n, recipe) in at_placement.chain(by_vnum).enumerate() {
        let comma = if n == 0 { "" } else { "," };
        let _ = write!(out, "{comma}{}", recipe.id);
    }
    out.push_str("]}");
    Ok(out)
}

/// The first live NPC of `spawn` on this shard, by instance then table order.
fn find(ctx: &Ctx<'_>, spawn: SpawnId) -> Option<NpcKey> {
    let world = ctx.world();
    world
        .instances()
        .flat_map(|(instance, _)| world.npcs(instance))
        .find(|(_, npc)| npc.spawn() == Some(spawn))
        .map(|(key, _)| key)
}

/// `text` as a JSON string.
fn json_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if u32::from(c) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
