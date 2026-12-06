//! NPC shops and crafting (`docs/spec/shops/`): the reference server's layouts, field by field, and the client's lines.

use std::borrow::Cow;

use packets::entity::EntityRef;
use packets::monsters::NpcTag;
use packets::shops::{
    Buy, CraftRequest, ItemWindow, NumberList, Produced, RecipeList, RecipeMaterials, Reputation, Sell, ShopEnd,
    ShopItems, ShopMemo, ShopRequest, ShopRow, ShopRows, ShopSkills, Sound,
};

use crate::support::wire;

#[test]
fn the_server_lines() {
    // Equipment `<type>.<slot>.<item>.<rarity>.<upgrade>.<price>.0.0`, other pockets `<type>.<slot>.<item>.-1.<price>`.
    wire!(
        ShopItems {
            kind: NpcTag,
            npc: 7,
            unknown_2: 0,
            tax: 110,
            rows: Some(ShopRows(Cow::Owned(vec![
                ShopRow::Gear {
                    slot: 0,
                    item: 1,
                    rarity: 1,
                    upgrade: 2,
                    price: 60
                },
                ShopRow::Stack {
                    pocket: 2,
                    slot: 1,
                    item: 1200,
                    price: 11
                },
            ]))),
        },
        "n_inv 2 7 0 110 0.0.1.1.2.60.0.0 2.1.1200.-1.11",
        ShopItems<'_>
    );
    // No row: the line ends after the shop type.
    wire!(
        ShopItems {
            kind: NpcTag,
            npc: 7,
            unknown_2: 0,
            tax: 100,
            rows: None,
        },
        "n_inv 2 7 0 100",
        ShopItems<'_>
    );
    wire!(
        ShopSkills {
            kind: NpcTag,
            npc: 4,
            unknown_2: 0,
            class_tab: 1,
            skills: Some(NumberList(Cow::Owned(vec![800, 801]))),
        },
        "n_inv 2 4 0 1 800 801",
        ShopSkills<'_>
    );
    wire!(
        ShopMemo {
            kind: 1,
            message: packets::chat::ChatText::new("You bought 1x Sword."),
        },
        "s_memo 1 You bought 1x Sword.",
        ShopMemo<'_>
    );
    wire!(
        Reputation {
            reputation: 70,
            reputation_icon: 0,
            dignity: -200,
            dignity_icon: 3,
        },
        "fd 70 0 -200 3",
        Reputation
    );
    wire!(
        RecipeList {
            kind: 2,
            items: Some(NumberList(Cow::Owned(vec![8, -100]))),
        },
        "m_list 2 8 -100",
        RecipeList<'_>
    );
    wire!(
        RecipeMaterials {
            kind: 3,
            amount: 1,
            materials: NumberList(Cow::Owned(vec![1003, 3, 1200, 2, -1])),
        },
        "m_list 3 1 1003 3 1200 2 -1",
        RecipeMaterials<'_>
    );
    wire!(
        Produced {
            kind: Produced::CRAFTED,
            item: 8,
            amount: 1,
            slot: 3,
            upgrade: 0,
            rarity: 0,
        },
        "pdti 11 8 1 3 0 0",
        Produced
    );
    wire!(ShopEnd { kind: 0 }, "shop_end 0", ShopEnd);
    wire!(
        Sound {
            kind: Sound::KIND,
            entity: EntityRef::player(ids::CharacterId::new(5)),
            sound: Sound::CRAFTED,
            unknown_4: 0,
        },
        "guri 19 1 5 1324 0",
        Sound
    );
    wire!(
        ItemWindow {
            code: 28,
            slot: 4,
            unknown_2: 0,
        },
        "wopen 28 4 0",
        ItemWindow
    );
}

#[test]
fn the_client_lines() {
    // The client's senders: `shopping <tab> 0 {kind} {id}`, `buy {int} {long}…`, `sell {int} {long}…`, `pdtse …`.
    let shopping: ShopRequest = proto::decode_line("shopping 1 0 2 7").unwrap();
    assert_eq!((shopping.tab, shopping.entity_kind, shopping.npc), (1, 2, 7));
    let buy: Buy = proto::decode_line("buy 2 7 3 10").unwrap();
    assert_eq!((buy.kind, buy.owner, buy.slot, buy.amount), (2, 7, 3, 10));
    let item: Sell = proto::decode_line("sell 2 7 2 5 3").unwrap();
    assert_eq!((item.data, item.slot, item.amount), (2, Some(5), Some(3)));
    let skill: Sell = proto::decode_line("sell 2 7 800").unwrap();
    assert_eq!((skill.data, skill.slot, skill.amount), (800, None, None));
    let materials: CraftRequest = proto::decode_line("pdtse 1 8").unwrap();
    assert_eq!((materials.kind, materials.item), (CraftRequest::MATERIALS, 8));
    let make: CraftRequest = proto::decode_line("pdtse 0 1012 0 0 0").unwrap();
    assert_eq!((make.kind, make.item, make.option), (0, 1012, Some(0)));
}
