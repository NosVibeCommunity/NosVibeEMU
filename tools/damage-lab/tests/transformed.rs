//! A transformed attacker (task 6.3, D110, D115): its card's numbers are in its sheet's attack, and its bar in its
//! side. The fixture builds a swordsman's sheet on the synthetic content transformed with card 50 (attack level 10:
//! 40 by the effect table, 5 at level 1 and 5 at level 10 from the bonuses), writes the side the lab reads from it,
//! and explains a hit with a rage effect (60.41: the bar's points × the value, as flat attack before defence) on a bar
//! of 7.

use std::path::Path;

use content::{Content, Formula};
use damage_lab::case::Observation;
use damage_lab::check::replay;
use damage_lab::explain::explain;
use ids::{CellonOptionId, Class, EquipSlot, ItemInstanceId, ItemVnum, RuneId, ShellOptionId, SkillVnum};
use rules::stats::{Bonus, Gear, Holder, StatSheet, Transformed, WornItem};

/// Card 50 worn and transformed with, at card level 20 with `attack` points spent on attack.
struct Card {
    attack: u16,
}

const CARD: ItemInstanceId = ItemInstanceId::new(1);

impl Gear for Card {
    fn worn(&self, slot: EquipSlot) -> Option<WornItem> {
        (slot == EquipSlot::Specialist).then_some(WornItem {
            instance: CARD,
            vnum: ItemVnum::new(50),
            upgrade: 0,
            bonus: Bonus::default(),
            fairy_rate: None,
            resistances: [0; 4],
        })
    }

    fn shell_line(&self, _: EquipSlot, _: usize) -> Option<(ShellOptionId, i32, u8)> {
        None
    }

    fn rune_line(&self, _: EquipSlot, _: usize) -> Option<(RuneId, u8)> {
        None
    }

    fn cellon_line(&self, _: EquipSlot, _: usize) -> Option<(CellonOptionId, i32)> {
        None
    }

    fn tattoo(&self, _: usize) -> Option<(SkillVnum, u8)> {
        None
    }

    fn transformed(&self) -> Option<Transformed> {
        Some(Transformed {
            instance: CARD,
            vnum: ItemVnum::new(50),
            upgrade: 0,
            level: 20,
            points: [self.attack, 0, 0, 0],
            perfection: [0; 8],
        })
    }
}

fn synthetic() -> Content {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../synthetic-content");
    content::load(&root).expect("the synthetic content")
}

fn sheet(content: &Content, attack: u16) -> StatSheet {
    let mut sheet = StatSheet::new();
    let holder = Holder {
        class: Class::Swordsman,
        level: 20,
    };
    sheet.rebuild(holder, &Card { attack }, content);
    sheet
}

/// The observation of a hit of the swordsman of `sheet` with its bar, on a level-20 plant without defence.
fn observation(sheet: &StatSheet, bar: Option<i32>) -> Observation {
    let main = sheet.main();
    let bar = bar.map_or(String::new(), |bar| format!(", bar = {bar}"));
    let text = format!(
        "name = \"transformed\"\n\
         attacker = {{ kind = \"player\", level = 20, own = [{}, {}], hit = {}{bar}, effects = [{{ bcard = \"60.41\", first = 2 }}] }}\n\
         target = {{ kind = \"monster\", level = 20, race = [0, 0] }}\n\
         skill = {{ kind = \"melee\" }}\n\
         observed = {{ min = 0, max = 0 }}\n",
        main.min, main.max, main.hit
    );
    toml::from_str(&text).expect("an observation")
}

/// The card's attack level adds 50 to the attacker's own attack, and the rage effect adds by the bar: the hit is
/// explained stage by stage, the rage modifier with it.
#[test]
fn a_transformed_attackers_hit_is_explained() {
    let content = synthetic();
    let formula = Formula::default();
    let bare = sheet(&content, 0);
    let card = sheet(&content, 15);
    assert_eq!(card.main().min - bare.main().min, 40 + 5 + 5, "attack level 10");
    let untransformed = replay(&observation(&bare, None), &formula).expect("a hit");
    let transformed = replay(&observation(&card, None), &formula).expect("a hit");
    assert!(
        transformed.min > untransformed.min,
        "the card's attack shows in the damage"
    );
    let raging = replay(&observation(&card, Some(7)), &formula).expect("a hit");
    // 60.41's value (2) times the bar (7) is flat attack before defence (reference server): +14 on the base attack,
    // not +14 % of the damage. The target has no defence and the hit no multiplier, so the damage rises by 14.
    assert_eq!(raging.min - transformed.min, 14, "the rage bar adds 14 flat attack");
    assert_eq!(raging.max - transformed.max, 14, "the rage bar adds 14 flat attack");
    let text = explain(&observation(&card, Some(7)), &formula).expect("explained");
    assert!(
        text.contains("attacker attack.flat.all 14"),
        "the rage modifier is in the breakdown:\n{text}"
    );
    assert!(
        !text.contains("dmg.total.common"),
        "the rage bonus is not a damage percent:\n{text}"
    );
}
