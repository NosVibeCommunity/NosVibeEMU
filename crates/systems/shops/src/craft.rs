//! Crafting: the lists an NPC's dialog or a producer item opens, and `pdtse` (D137; `docs/spec/shops/crafting.md`).

use crate::Reads;
use crate::items::{self, give, held, lands_new_after, take};
use crate::messages;
use content::{Producer, RecipeDef, View};
use game_api::items::ItemInstance;
use game_api::{Ctx, ItemUseCall, ItemUsed, NpcKey, NpcRunCall, OpenWindow, PacketError, PlayerKey, WindowKind};
use ids::{EquipSlot, ItemInstanceId, ItemVnum, Rarity};
use packets::chat::ChatColor;
use packets::entity::EntityRef;
use packets::npcs::{self, run_kind, window_code};
use packets::shops::{CraftRequest, ItemWindow, NumberList, Produced, RecipeList, RecipeMaterials, ShopEnd, Sound};
use rules::items::rarity;
use std::borrow::Cow;

/// The recipes of `npc`: its placement's, or when it has none, its vnum's (reference: the NPC's own list, else its
/// monster's).
fn npc_producer(ctx: &Ctx<'_>, view: View<'_, Reads>, npc: NpcKey) -> Option<Producer> {
    let npc = ctx.npc(npc)?;
    let recipes = view.recipes();
    let at = npc.spawn().map(Producer::Npc);
    if let Some(at) = at.filter(|&at| recipes.of(at).next().is_some()) {
        return Some(at);
    }
    let by_vnum = Producer::NpcVnum(npc.vnum);
    recipes.of(by_vnum).next().is_some().then_some(by_vnum)
}

/// The items a producer's recipes make, in recipe order.
fn made_by(view: View<'_, Reads>, producer: Producer) -> Vec<i32> {
    view.recipes()
        .of(producer)
        .filter_map(|recipe| i32::try_from(recipe.item.get()).ok())
        .collect()
}

/// `n_run 14 <arg> 2 <npc>` (the npcs system checked the NPC: in reach, its dialog has the button): its recipes (the
/// placement's, else the NPC vnum's), the crafting window recorded (`Npc { code: 27 }`), `wopen 27 0` and `m_list 2
/// <items> -100`. An NPC without recipes: nothing.
///
/// Source: reference server, the recipe list run handler (`wopen` crafting, the NPC's recipes or its monster's, `m_list
/// 2 … -100`).
///
/// # Errors
/// [`PacketError::NotNow`] without an NPC.
pub fn open_at_npc(ctx: &mut Ctx<'_>, player: PlayerKey, call: NpcRunCall) -> Result<(), PacketError> {
    let npc = call.npc.ok_or(PacketError::NotNow)?;
    let view = ctx.view::<Reads>();
    let Some(producer) = npc_producer(ctx, view, npc) else {
        return Ok(());
    };
    let mut list = made_by(view, producer);
    list.push(RecipeList::NPC_MARK);
    let p = ctx.player_mut(player).ok_or(PacketError::NotNow)?;
    p.open_window(OpenWindow {
        window: WindowKind::Npc {
            code: window_code::CRAFTING,
        },
        npc: Some(npc),
        version: view.version(),
        shown: None,
    });
    ctx.send(
        player,
        &npcs::OpenWindow {
            code: window_code::CRAFTING,
            data: 0,
        },
    );
    ctx.send(
        player,
        &RecipeList {
            kind: RecipeList::KIND,
            items: Some(NumberList(Cow::Owned(list))),
        },
    );
    Ok(())
}

/// The use of a producer item (`u_i`, item kind production, effect 100): its recipes, the item's crafting window
/// recorded (`Item { code: 28, pocket, slot }`), `wopen 28 <slot> 0` and `m_list 2 <items>`. The item is kept (a recipe
/// may list it as a material). An item without recipes: nothing.
///
/// Source: reference server, the producer item's handler (`wopen` crafting items with the item's slot, `m_list 2`).
///
/// # Errors
/// [`PacketError::NotNow`] for a player not in the world.
pub fn open_with_item(ctx: &mut Ctx<'_>, player: PlayerKey, call: ItemUseCall<'_>) -> Result<ItemUsed, PacketError> {
    let view = ctx.view::<Reads>();
    let producer = Producer::Item(call.vnum);
    let list = made_by(view, producer);
    if list.is_empty() {
        return Ok(ItemUsed::Kept);
    }
    let p = ctx.player_mut(player).ok_or(PacketError::NotNow)?;
    p.open_window(OpenWindow {
        window: WindowKind::Item {
            code: window_code::ITEM_CRAFTING,
            pocket: call.pocket,
            slot: call.slot,
        },
        npc: None,
        version: view.version(),
        shown: None,
    });
    ctx.send(
        player,
        &ItemWindow {
            code: window_code::ITEM_CRAFTING,
            slot: call.slot,
            unknown_2: 0,
        },
    );
    ctx.send(
        player,
        &RecipeList {
            kind: RecipeList::KIND,
            items: Some(NumberList(Cow::Owned(list))),
        },
    );
    Ok(ItemUsed::Kept)
}

/// The crafting window `player` has open, usable now.
struct Crafting {
    /// Its producer.
    producer: Producer,
    /// Whether it is a producer item's.
    by_item: bool,
    /// The window, to record the content version whose requirements were shown last.
    window: OpenWindow,
}

/// Why a crafting window is not usable now.
enum Unusable {
    /// None open, or not now (out of reach, dead, the item moved): refused, the window kept.
    NotNow,
    /// The NPC no longer offers crafting, or has no recipes left (a reload): the window is closed.
    Gone,
}

/// Whether `npc` still offers its crafting list (`n_run 14`): a button of its dialog, with any argument, or its shop
/// sign's crafting service (`Ctx::npc_offers_run`, as the npcs system checks the button at `n_run`).
fn offers_crafting(ctx: &Ctx<'_>, player: PlayerKey, npc: NpcKey) -> bool {
    let kind = i32::from(run_kind::CRAFTING);
    ctx.npc_dialog(player, npc)
        .is_some_and(|dialog| dialog.offers_run_kind(kind))
        || ctx.npc_offers_run(player, npc, kind, 0)
}

/// The crafting window `player` has open: an NPC's (still within reach, the player alive, and still offering it: a
/// reload that took the button, the sign's service or the recipes away closes it, PR #18 F7) or a producer item's
/// (still at its place, the player alive and on a map).
fn open_producer(ctx: &Ctx<'_>, view: View<'_, Reads>, player: PlayerKey) -> Result<Crafting, Unusable> {
    let window = *ctx.player(player).and_then(|p| p.window()).ok_or(Unusable::NotNow)?;
    let (producer, by_item) = match window.window {
        WindowKind::Npc {
            code: window_code::CRAFTING,
        } => {
            let npc = window.npc.ok_or(Unusable::NotNow)?;
            ctx.npc_in_reach(player, npc).map_err(|_| Unusable::NotNow)?;
            if !offers_crafting(ctx, player, npc) {
                return Err(Unusable::Gone);
            }
            (npc_producer(ctx, view, npc).ok_or(Unusable::Gone)?, false)
        }
        WindowKind::Item {
            code: window_code::ITEM_CRAFTING,
            pocket,
            slot,
        } => {
            // As at its use (`u_i`): alive and on a map (council P7A N11; an NPC's window checks it with the reach).
            let p = ctx.player(player).ok_or(Unusable::NotNow)?;
            if p.location().is_none() || p.hp == 0 || p.fight.is_dead() {
                return Err(Unusable::NotNow);
            }
            let item = p
                .items()
                .get(game_api::items::ItemPlace::Pocket(pocket, slot))
                .ok_or(Unusable::NotNow)?;
            (Producer::Item(item.vnum), true)
        }
        _ => return Err(Unusable::NotNow),
    };
    Ok(Crafting {
        producer,
        by_item,
        window,
    })
}

/// `pdtse <kind> <item> …` in an open crafting window (its NPC within reach and still offering it, or its producer item
/// still in its slot; an NPC's window whose offer a reload took away is closed): the producer's recipe that makes
/// `item` (none: `m_list 3 0 -1`). Kind 1 answers its materials (`m_list 3 <amount> <material> <amount>… -1`) and
/// records on the window that recipe and the content version they were shown under; otherwise it is made
/// ([`craft`]), unless the content changed since the window was opened (a reload) and this recipe's materials were not
/// shown since: then they are shown and recorded, and nothing is made (PR #18 F6, F9: the player spends only what it
/// was shown, per recipe). Refused while a durable answer is held (D141).
///
/// Source: reference server, the `pdtse` handler (the last producer item used, else the last NPC; the empty answer;
/// type 1 the materials); the open window and the reach are ours (D133, D137: the reference remembers the last NPC or
/// item without checking either).
///
/// # Errors
/// [`PacketError::Malformed`] when the line is not a `pdtse`; [`PacketError::NotNow`] without a crafting window.
pub fn pdtse(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let packet: CraftRequest = game_api::decode(line)?;
    let view = ctx.view::<Reads>();
    let Crafting {
        producer,
        by_item,
        window,
    } = match open_producer(ctx, view, player) {
        Ok(open) => open,
        Err(Unusable::NotNow) => return Err(PacketError::NotNow),
        Err(Unusable::Gone) => {
            if let Some(p) = ctx.player_mut(player) {
                p.close_window();
            }
            return Err(PacketError::NotNow);
        }
    };
    if ctx.busy(player) {
        messages::say(ctx, player, ChatColor::YELLOW, messages::BUSY);
        return Ok(());
    }
    let recipe = u32::try_from(packet.item)
        .ok()
        .and_then(|item| view.recipes().making(producer, ItemVnum::new(item)));
    let Some(recipe) = recipe else {
        ctx.send(
            player,
            &RecipeMaterials {
                kind: RecipeMaterials::KIND,
                amount: 0,
                materials: NumberList(Cow::Borrowed(&[-1])),
            },
        );
        return Ok(());
    };
    let now = Some((recipe.item, view.version()));
    let shown = window.version == view.version() || window.shown == now;
    if packet.kind == CraftRequest::MATERIALS || !shown {
        if window.shown != now
            && let Some(p) = ctx.player_mut(player)
        {
            p.open_window(OpenWindow { shown: now, ..window });
        }
        let mut materials: Vec<i32> = recipe
            .materials
            .iter()
            .flat_map(|material| [i32::try_from(material.item).unwrap_or(0), i32::from(material.amount)])
            .collect();
        materials.push(-1);
        ctx.send(
            player,
            &RecipeMaterials {
                kind: RecipeMaterials::KIND,
                amount: recipe.amount,
                materials: NumberList(Cow::Owned(materials)),
            },
        );
        return Ok(());
    }
    craft(ctx, player, recipe, by_item)
}

/// Makes `recipe`: every material held (else nothing, as the reference), room for the result in the inventory as it
/// will be once the materials are taken (else a yellow chat line), its item number taken when it lands in a slot of
/// its own; then the materials are taken (`destroyed` or `changed`) and the result made (`created`), all with source
/// `craft <recipe>`: a heroic result takes the recipe's rarity (content; the reference's random 0–9 is out of the item
/// range), its rarity bonus rolled (`rules::items::rarity`); `pdti 11 <item> <amount> <slot> <upgrade> <rarity>`, the
/// sound 1324, the message, and `shop_end 0` after a producer item's recipe (its window closed). Crafting always
/// succeeds.
///
/// Source: reference server, the `pdtse` handler (its checks and their order, the materials removed, the result added,
/// `pdti`, the sound and the message, `shop_end` for an item's recipe).
fn craft(ctx: &mut Ctx<'_>, player: PlayerKey, recipe: &RecipeDef, by_item: bool) -> Result<(), PacketError> {
    let view = ctx.view::<Reads>();
    let p = ctx.player(player).ok_or(PacketError::NotNow)?;
    let mut materials = Vec::with_capacity(recipe.materials.len());
    for material in &recipe.materials {
        let vnum = material.vnum();
        let pocket = view.item_attributes(vnum).ok_or(PacketError::NotNow)?.pocket;
        if held(p, vnum, pocket) < u32::from(material.amount) {
            return Ok(());
        }
        materials.push((vnum, pocket, material.amount));
    }
    let stats = view.item(recipe.item).ok_or(PacketError::NotNow)?;
    let attributes = view.item_attributes(recipe.item).ok_or(PacketError::NotNow)?;
    let stack = if stats.kind.is_wearable() {
        1
    } else {
        attributes.stack.max(1)
    };
    if recipe.amount > stack {
        return Err(PacketError::NotNow);
    }
    let mut item = ItemInstance::new(ItemInstanceId::new(0), recipe.item, recipe.amount);
    if stats.heroic {
        item.rarity = Rarity::new(recipe.rarity).unwrap_or(Rarity::NORMAL);
    }
    // Where the result lands once the materials are taken (they may free a slot before an equal stack).
    let Some(new) = lands_new_after(p, &item, (attributes.pocket, stack), &materials) else {
        messages::say(ctx, player, ChatColor::YELLOW, messages::NO_ROOM);
        return Ok(());
    };
    if new {
        item.id = ctx.new_item_id(recipe.item).map_err(|_| PacketError::NotNow)?;
    }
    // Every check passed: from here nothing refuses.
    if matches!(
        stats.slot,
        Some(EquipSlot::MainWeapon | EquipSlot::SecondaryWeapon | EquipSlot::Armor)
    ) {
        item.bonus = rarity::roll(stats, item.rarity.get(), ctx.rng());
    }
    let source = format!("craft {}", recipe.id);
    for (vnum, pocket, amount) in materials {
        take(ctx, player, (vnum, pocket), amount, &source);
    }
    let (upgrade, rarity) = (item.upgrade, item.rarity.get());
    let detail = format!("{{\"rarity\":{rarity},\"upgrade\":{upgrade}}}");
    let place = give(ctx, player, item, (attributes.pocket, stack), &source, detail);
    let slot = match place {
        Some(game_api::items::ItemPlace::Pocket(_, slot)) => slot,
        _ => 0,
    };
    let Some(character) = ctx.player(player).map(game_api::Player::character) else {
        return Ok(());
    };
    ctx.send(
        player,
        &Produced {
            kind: Produced::CRAFTED,
            item: recipe.item.get(),
            amount: recipe.amount,
            slot,
            upgrade,
            rarity,
        },
    );
    ctx.send(
        player,
        &Sound {
            kind: Sound::KIND,
            entity: EntityRef::player(character),
            sound: Sound::CRAFTED,
            unknown_4: 0,
        },
    );
    messages::middle(
        ctx,
        player,
        &messages::crafted(items::name(view, recipe.item), recipe.amount),
    );
    if by_item {
        if let Some(p) = ctx.player_mut(player) {
            p.close_window();
        }
        ctx.send(player, &ShopEnd { kind: 0 });
    }
    Ok(())
}
