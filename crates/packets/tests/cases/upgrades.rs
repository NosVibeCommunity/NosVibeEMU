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

/// The shell upgrade, rune carving and tattoo packets (`docs/spec/upgrades/{shells,runes,tattoos}.md`): the layouts of
/// the second reference server's `su_suc` and the reference's `ru_suc`, `guri 12`, `req_info`, `tchange`.
#[test]
fn the_carving_packets() {
    use packets::items::RuneEntry;
    use packets::upgrades::{
        InfoRequest, OpenScrollWindow, RuneCarved, ShellUpgradeWindow, TattooChange, WeightedShellLine,
        WeightedShellLines,
    };
    use std::borrow::Cow;
    let lines = [
        WeightedShellLine {
            rank: 1,
            option: 1,
            value: 15,
            weight: 2,
        },
        WeightedShellLine {
            rank: 2,
            option: 9,
            value: 8,
            weight: 0,
        },
    ];
    wire!(
        ShellUpgradeWindow {
            when: ShellUpgradeWindow::AFTER,
            side: 0,
            weight: 2,
            count: 2,
            lines: WeightedShellLines(Cow::Borrowed(&lines)),
            closing: 100,
        },
        "su_suc 2 0 2 2 1.1.15.2 2.9.8.0 100",
        ShellUpgradeWindow
    );
    wire!(
        RuneCarved {
            unknown: 0,
            line: RuneEntry {
                kind: 3,
                sub: 1,
                first: 28,
                second: 0,
                level: 1,
            },
            dialog: RuneCarved::DIALOG,
            item: 1,
            level: 1,
        },
        "ru_suc 0 3.1.28.0.1 2448 1 1",
        RuneCarved
    );
    wire!(
        OpenScrollWindow {
            kind: 12,
            argument: 1,
            character: 7,
            window: OpenScrollWindow::SHELL,
            mode: 151,
        },
        "guri 12 1 7 118 151",
        OpenScrollWindow
    );
    let request: InfoRequest = channel_packet("req_info 14 3").unwrap();
    assert_eq!((request.kind, request.target, request.extra), (14, 3, None));
    let change: TattooChange = channel_packet("tchange 1 700 701").unwrap();
    assert_eq!((change.kind, change.skill, change.target), (1, 700, Some(701)));
    let random: TattooChange = channel_packet("tchange 2 700").unwrap();
    assert_eq!(random.target, None);
    let pattern: TattooChange = channel_packet("tchange 0 700 18").unwrap();
    assert_eq!((pattern.kind, pattern.target), (TattooChange::PATTERN, Some(18)));
}
