//! The tests of `system-shops` (`AGENTS.md` §5: one integration-test binary): the prices alone, then the simulator
//! running the game's systems on the synthetic content, a client through the real codec. The town (map 1) has NPC
//! placement 1 (client ID 1) on (20, 2) with dialog 100 and an item shop (tab 1: a weapon of rarity 1 and upgrade 2 at
//! 55, a material at 10, an armour at its own 120; tab 2 priced in reputation: a stack at 100, a weapon at 50) and two
//! recipes; the field's NPC 2 teaches skills.

#[path = "price.rs"]
mod price;
#[path = "shop.rs"]
mod shop;
#[path = "support.rs"]
mod support;
