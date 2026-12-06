//! The upgrades (`docs/spec/upgrades/equipment.md`): `up_gr` as the client sends it, the answers' layouts.

use packets::upgrades::{LinesEffect, PickItem, Produced, ShopEnd, UpgradeRequest, upgrade_type};

use crate::support::{channel_packet, wire};

/// Each type's layout as the reference server reads it: the equipment upgrade names the item, the sum two, cellons the
/// jewel's pocket and slot then the cellon's, rarity's confirmation in the third field.
#[test]
fn up_gr_reads_every_layout() {
    let one: UpgradeRequest = channel_packet("up_gr 1 0 4").unwrap();
    assert_eq!(
        (one.kind, one.pocket, one.slot, one.pocket2),
        (upgrade_type::EQUIPMENT, 0, 4, None)
    );
    let sum: UpgradeRequest = channel_packet("up_gr 8 0 2 0 5").unwrap();
    assert_eq!((sum.pocket2, sum.slot2), (Some(0), Some(5)));
    let cellon: UpgradeRequest = channel_packet("up_gr 3 0 0 6 0 1 9").unwrap();
    assert_eq!(
        (cellon.pocket, cellon.pocket2, cellon.pocket3, cellon.slot3),
        (0, Some(6), Some(1), Some(9))
    );
    let confirmed: UpgradeRequest = channel_packet("up_gr 7 0 3 1").unwrap();
    assert_eq!(confirmed.pocket2, Some(1));
    assert!(channel_packet::<UpgradeRequest>("up_gr x 0 1").is_err());
}

#[test]
fn the_answers() {
    wire!(ShopEnd::NPC, "shop_end 1", ShopEnd);
    wire!(
        Produced {
            kind: Produced::FUSED,
            item: 150,
            amount: 1,
            slot: 3,
            upgrade: 4,
            rarity: 0,
        },
        "pdti 10 150 1 3 4 0",
        Produced
    );
    wire!(
        PickItem {
            kind: 18,
            argument: PickItem::PERFUME,
            value: 0,
            character: 7,
        },
        "guri 18 1 0 7",
        PickItem
    );
    wire!(LinesEffect::CHANGED, "guri 17 0 0 1", LinesEffect);
}
