# Upgrades: rarity gambling

Task 7.5 (`docs/plan/phase-7.md`, D146): rarity gambling at the NPC's rarity window, with the protection scroll or a
worn amulet. Code: `crates/systems/upgrades/src/rarity.rs`, the bonus roll `rules::items::rarity` (task 7.4). The
system's routing, the attempt shape and the rolls: [`equipment.md`](equipment.md) §2; amulet charges: §3.1 there.
Content: `upgrades/equipment.toml` `[rarity]` (gold, materials, the scroll, the success by rarity, the weights,
`[[rarity.amulet]]`).

## 1. Packets

| Packet | Direction | Fields | Source |
|---|---|---|---|
| `up_gr 7 <pocket> <slot> [1]` | C→S | the item; the fourth field `1` once the question is answered yes | reference (upgrade packet handler, rarify extension) |
| `up_gr 21 <pocket> <slot>` | C→S | with the protection scroll | reference |
| `qna #up_gr^7^0^<slot>^1 <text>` | S→C | the question before an unprotected gamble | reference (the "no protection, continue?" question) |
| `eff 1 <id> 3005` / `3004` | S→C, map | success / a protected failure | reference |
| `shop_end 0`/`2` | S→C | after spending the scroll: `2` none left, else `0` | reference |
| `guri 6 1 <id> 0 0` | S→map | the end of every attempt and refusal | reference |

## 2. Rules

| Rule | Source |
|---|---|
| Window 7 (or 21) open and in reach; busy refused ([`equipment.md`](equipment.md) §2) | plan D144 |
| The item: in the equipment pocket, a main weapon, secondary weapon or armour; anything else, the guri | reference |
| **The scroll's mode first:** `up_gr 21` is the scroll's gamble whatever amulet is worn: no amulet bonus, no increase, no amulet's heroic refusal, no charge spent | reference (the upgrade packet handler passes no amulet with the scroll); council P7B U7 |
| For `up_gr 7`, the **worn amulet** (`[[rarity.amulet]]` row of the item worn in the amulet slot) decides the mode. A heroic amulet on a normal item: "You can't gamble non-heroic items with that.", a normal one on a heroic item: "You can't gamble a heroic item." (middle, guri) | reference |
| **Increase amulet:** the rarity one higher, no cost and no roll, refused at the highest (7 normal, 8 heroic: "You already have the highest rarity!"); a charge spent (one: it is gone) | reference; plan D146 (not the reference's lowering at the top, nor its heroic 8 lowered to 7) |
| **Protection:** `up_gr 21` the scroll (refused on a heroic item, "You can't gamble a heroic item."); for `7` a worn protection amulet; else none | reference |
| **No protection** and no confirmation: the question (`qna`), nothing spent, nothing else sent. The answer comes back as `up_gr 7 0 <slot> 1` | reference |
| Cost: `[rarity] gold` and its materials; the scroll with `21`. Missing: as in [`equipment.md`](equipment.md) §3 | reference |
| Success rate: `rarity_success` of the rarity before plus the amulet's `bonus` (`7` only), capped at 10,000; a rarity below 0 always succeeds | reference |
| Roll the outcome, then (on success) the new rarity by the weights of rarities up to the item's highest (7 normal, 8 heroic) | reference; plan D143, D146 (the reference draws 8 for normal items: not copied) |
| With the scroll, a drawn rarity applies only when higher than the one before; otherwise the item is kept ("kept") | reference |
| **Applied:** the rarity set and the rarity bonus rolled again (`rules::items::rarity::roll`, the shard's generator, after the draws), `ItemChanged`; `eff 3005`; "Gambling succeeded! New rarity level: <n>" green and in the middle | reference; task 7.4 |
| **Kept** (scroll, not higher) or **failed with the scroll:** `eff 3004`; "Gambling failed, but the item was saved from destruction." red and in the middle | reference |
| **Failed with an amulet:** a charge spent; "The item was not destroyed, thanks to the amulet!" | reference |
| **Failed unprotected:** the item destroyed; "Gambling failed! The item was destroyed." | reference |
| Detail: `{"roll":…,"of":10000,"outcome":"success|kept|fail","rarity":[before,after],"drawn":…}`; the increase amulet's `{"outcome":"increase","amulet":<item>,"rarity":[before,after]}` | plan D142 |
| **Shell amulets** (`shell = true`: the reference's random champion amulet on a gamble's success, its first increase champion amulet on an increase), after the new rarity is set and the bonus rolled: a shell kind drawn, with even odds, among PvP and perfect (`rarity::AMULET_SHELLS`) of those whose table for the item's side (armour or weapon) and new rarity can draw a line (`rules::items::shells::drawable`), then its lines by the shells' rules (`rules::items::shells::draw`, task 7.6) at level 99 (`AMULET_SHELL_LEVEL`). The new shell replaces the item's; a draw with no line leaves none. No drawable table: the shell is unchanged. The event's detail adds `"shell":{"kind":"pvp|perfect","lines":n}` | reference (gambling event handler: a PvP or a perfect shell, even odds, the item's rarity, level 99, the old shell removed); *ours*: only kinds the content can draw (the reference draws a kind with no table and leaves the item without a shell) |

## 3. Open questions

1. **The scroll on heroic items.** The reference refuses it; whether a heroic scroll exists in the official game is for
   the content.
2. **The confirmation's `1`.** It rides in the packet's fourth field, which the client fills from the question's
   arguments; a client that sends it without asking skips the question (the cost and the risk are the same, the
   question only warns).
