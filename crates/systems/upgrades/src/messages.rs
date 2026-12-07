//! What the player is told, in English (the server's translations are not built: `docs/spec/world/portals.md`).
//!
//! Source of every text: reference server, its English game dialog texts (the key is named on each), unless it says
//! "ours".

use std::fmt::Write as _;

/// An attempt while the answer of an earlier one waits for its save (D141; ours: the reference has no hold), in the
/// chat in yellow.
pub const BUSY: &str = "Your last action is still being saved. Try again in a moment.";

/// `INTERACTION_MESSAGE_NOT_ENOUGH_GOLD`.
pub const NOT_ENOUGH_GOLD: &str = "Not enough gold.";

/// `UPGRADE_MESSAGE_SUCCESS`.
pub const UPGRADE_SUCCESS: &str = "Upgrade successful!";

/// `UPGRADE_MESSAGE_FAILED`.
pub const UPGRADE_FAILED: &str = "Upgrade failed!";

/// `UPGRADE_MESSAGE_FAILED_ITEM_SAVED`.
pub const UPGRADE_SAVED: &str = "Upgrade failed but the item was saved.";

/// `INFORMATION_CHATMESSAGE_SCROLL_PROTECT_USED`.
pub const SCROLL_USED: &str = "Protection Scroll has been used!";

/// `UPGRADE_MESSAGE_FIXED`.
pub const FIXED: &str = "Level fixed.";

/// An attempt on a fixed item without the reinforcement amulet (`GAMBLING_CHATMESSAGE_ITEM_IS_FIXED`, the text the
/// reference uses for both), in the chat in yellow.
pub const ITEM_FIXED: &str = "You can't gamble with fixed level items.";

/// `GAMBLING_INFO_AMULET_DESTROYED`, a modal once an amulet's last charge is spent.
pub const AMULET_SPENT: &str = "CAUTION: The protection amulet has expired because all uses have been spent.";

/// `GLOBAL_PLAYER_EVENT_SHOUTMESSAGE_UPGRADE`: `{0}` the player, `{1}` the item, `{2}` the upgrade.
#[must_use]
pub fn upgraded(player: &str, item: &str, upgrade: u8) -> String {
    let mut line = String::new();
    let _ = write!(
        line,
        "Congratulations! {player} has upgraded their {item} to +{upgrade}!"
    );
    line
}

/// `SUM_MESSAGE_SUCCESS`.
pub const SUM_SUCCESS: &str = "Combination successful!";

/// `SUM_MESSAGE_FAILED`.
pub const SUM_FAILED: &str = "Combination failed.";

/// A sum the rules refuse (ours: the reference refuses silently; D146 "every refusal answered").
pub const SUM_REFUSED: &str = "These items can't be combined.";

/// `INFORMATION_SHOUTMESSAGE_PARTNER_ITEM_DONE`.
pub const PARTNER_DONE: &str = "The item has been changed into partner equipment.";

/// An item that has no partner version (ours: the reference answers only `shop_end`).
pub const PARTNER_REFUSED: &str = "This item can't be changed into partner equipment.";

/// `PERFUME_BIND_CHARACTER_SUCCESSFUL`.
pub const PERFUMED: &str = "You have removed the previous owner's smell and made it your own.";

/// An item perfume cannot take (not bound to another, no band; ours: the reference answers nothing).
pub const PERFUME_REFUSED: &str = "Perfume can't be used on this item.";

/// `CELLON_SHOUTMESSAGE_SUCCESS`.
pub const CELLON_SUCCESS: &str = "Option added.";

/// `CELLON_SHOUTMESSAGE_FAIL`.
pub const CELLON_FAILED: &str = "The Cellon has disappeared because you failed to add options.";

/// `CELLON_SHOUTMESSAGE_LEVEL_TOO_HIGH`.
pub const CELLON_TOO_HIGH: &str = "The Cellon level too high for this accessory.";

/// `CELLON_SHOUTMESSAGE_OPTIONS_FULL`.
pub const CELLON_FULL: &str = "The accessory slots are already full!";

/// `CELLON_SHOUTMESSAGE_ERASED`.
pub const CELLON_ERASED: &str = "The cellon option has been erased.";

/// `ITEM_MESSAGE_ERASER_NO_CELLON`.
pub const ERASER_NOTHING: &str = "You can't erase cellon options because there aren't any.";

/// `GAMBLING_MESSAGE_SUCCESS`: `{0}` the new rarity.
#[must_use]
pub fn gambled(rarity: i8) -> String {
    let mut line = String::new();
    let _ = write!(line, "Gambling succeeded! New rarity level: {rarity}");
    line
}

/// `GAMBLING_MESSAGE_FAILED`.
pub const GAMBLE_FAILED: &str = "Gambling failed! The item was destroyed.";

/// `GAMBLING_MESSAGE_FAILED_ITEM_SAVED`.
pub const GAMBLE_SAVED: &str = "Gambling failed, but the item was saved from destruction.";

/// `GAMBLING_MESSAGE_AMULET_FAIL_SAVED`.
pub const GAMBLE_AMULET_SAVED: &str = "The item was not destroyed, thanks to the amulet!";

/// `GAMBLING_MESSAGE_ITEM_IS_HEROIC`.
pub const GAMBLE_HEROIC: &str = "You can't gamble a heroic item.";

/// `GAMBLING_CHATMESSAGE_ITEM_IS_NOT_HEROIC`.
pub const GAMBLE_NOT_HEROIC: &str = "You can't gamble non-heroic items with that.";

/// `GAMBLING_MESSAGE_ALREADY_MAX_RARE`.
pub const GAMBLE_MAX: &str = "You already have the highest rarity!";

/// `GAMBLING_NO_PROTECTION_CONTINUE`, the question before an unprotected gamble.
pub const GAMBLE_ASK: &str =
    "You have no protection amulet. If gambling fails, the item will be destroyed. Do you want to continue?";

/// A card upgrade's success (`UPGRADE_MESSAGE_SP_SUCCESS`).
pub const CARD_SUCCESS: &str = "Specialist Card upgraded successfully!";

/// A card upgrade's failure (`UPGRADE_MESSAGE_SP_FAILED`).
pub const CARD_FAILED: &str = "SP upgrading failed!";

/// A protected card upgrade that rolled the destruction (`UPGRADE_MESSAGE_SP_FAILED_SAVED`).
pub const CARD_SAVED: &str = "Specialist Card upgrading failed but item was saved.";

/// A card the upgrade destroyed (`UPGRADE_MESSAGE_SP_DESTROYED`).
pub const CARD_DESTROYED: &str = "Specialist Card soul has been destroyed!";

/// An attempt on a destroyed card (`ITEM_SHOUTMESSAGE_CANT_UPGRADE_DESTROYED_SP`), in the middle of the screen.
pub const CARD_DEAD: &str = "You can't upgrade Specialist Card with a dead soul!";

/// `INFORMATION_SHOUTMESSAGE_SP_LVL_LOW`: `{0}` the card level the step needs, in the middle of the screen.
#[must_use]
pub fn card_level_low(level: u8) -> String {
    let mut line = String::new();
    let _ = write!(line, "Specialist must have at least level {level} to upgrade!");
    line
}

/// A perfection's failure (`PERFECTSP_MESSAGE_FAILURE`).
pub const PERFECTION_FAILED: &str = "SP Perfection failed!";

/// The names of the perfection values, in the card's order (`PERFECTSP_ATTACK` ... `PERFECTSP_SHADOW`).
pub const PERFECTION_VALUES: [&str; 8] = [
    "Attack",
    "Defense",
    "Element",
    "HP/MP",
    "Fire Resistance",
    "Water Resistance",
    "Light Resistance",
    "Shadow Resistance",
];

/// `PERFECTSP_MESSAGE_SUCCESS`: `{0}` the value's name, `{1}` the points it gained.
#[must_use]
pub fn perfected(value: &str, points: u8) -> String {
    let mut line = String::new();
    let _ = write!(line, "Perfection successful: {value} +{points}");
    line
}

/// A card whose every value is at its most (ours: the reference's draw has nothing left and fails), in the middle of
/// the screen.
pub const PERFECTION_FULL: &str = "This Specialist Card can't be perfected any further.";

/// `ITEM_MESSAGE_CANT_USE`, in the middle of the screen.
pub const CANT_USE: &str = "You can't use this item.";

/// A wings item untransformed (`INFORMATION_SHOUTMESSAGE_NO_SPECIALIST_CARD`), in the middle of the screen.
pub const NO_CARD: &str = "You are not wearing a Specialist Card!";

/// A wings item on a card at +0 (`INTERACTION_SHOUTMESSAGE_NEED_SP_UPGRADE_FOR_WINGS`), in the middle of the screen.
pub const WINGS_NEED_UPGRADE: &str =
    "To change the wings of the Specialist Card, it must have an upgrade level higher than 0.";

/// The wings the card already has (`ITEM_SHOUTMESSAGE_SAME_SP_WINGS_ALREADY_SET`), in the middle of the screen.
pub const SAME_WINGS: &str = "You can't use the same wings!";

/// A wings look item on a card with no wings (`NEED_WINGS`), in the middle of the screen.
pub const NEED_WINGS: &str = "Your Specialist Card needs wings to use this.";

/// A colour changer on wings it does not colour (`EXCEPTION_RETRO_WINGS`), in the chat in yellow.
pub const WRONG_WINGS: &str = "You only can use this item if you are using a Retro Wings.";

/// The question before a wings item (`ITEM_DIALOG_ASK_CHANGE_SP_WINGS`).
pub const ASK_WINGS: &str = "Do you want to change your specialist wings?";

/// A dragon gem on a card below +20 (`SPECIALIST_NEED_MAX_UPGRADE`), a modal.
pub const GEM_NEEDS_MAX: &str =
    "Only Specialist Cards upgraded to +20 or higher can be enchanted with a dragon element.";

/// A dragon gem used (`SPECIALIST_ENCHANTED`), in the middle of the screen.
pub const GEM_SET: &str = "The Specialist Card has been enchanted with a dragon element.";

/// The release scroll on an item that is not fixed (*ours*: the reference answers `GAMBLING_CHATMESSAGE_ITEM_IS_FIXED`,
/// which says the opposite), in red.
pub const NOT_FIXED: &str = "This item's level is not fixed.";

/// An item released from its fixed level (`ITEM_CHATMESSAGE_UNFIXED`), in green.
pub const RELEASED: &str = "Your item is no longer level fixed!";

/// A destroyed card revived (`SPECIALIST_SHOUTMESSAGE_RESURRECTED`), in the middle.
pub const REVIVED: &str = "Your Specialist Card soul has been resurrected!";
