# NPC windows

Task 7.3 (`docs/plan/phase-7.md`, D133): the windows an NPC's dialog opens and the server's record of them. Code:
`crates/world/src/interaction.rs` (`WindowKind`, `OpenWindow`), `crates/world/src/player.rs` (`Player::window`,
`open_window`, `close_window`), `crates/systems/npcs/src/windows.rs`. Talking and buttons: [`dialogs.md`](dialogs.md).

## 1. Packets

| Packet | Direction | Fields | Source |
|---|---|---|---|
| `wopen <code> <data>` | S→C | the window's code; `0`, or the slot of the item that opened it | reference (the window packets: `wopen <type> 0`, `wopen <type> <data> [<value>]`) |

Codes used in Phase 7 (`packets::npcs::window_code`; reference: its window type enum): 1 upgrade, 3 jewellery
(cellons), 7 rarity, 8 sum of gloves and boots, 9 specialist upgrade, 27 an NPC's crafting list, 28 a producer item's
crafting list, 41 specialist perfection; the scroll variants (20, 21, 25, 26, 35, 38, 42, 43) are opened by their
items (7.5–7.7).

## 2. The open window

| Rule | Source |
|---|---|
| The server records **one** open window per player: `OpenWindow { window, npc, version }` in the boxed `Interaction` (with the held answer and forced outcomes, D141, D143): no inline byte on the player; the box exists only while something is in it | plan D133 |
| `window` is `Shop { tab, tax }` (`shopping`, 7.4: the tab and the dignity tax it was listed with), `Npc { code }` (a window an NPC's dialog opened: its `wopen` code), or `Item { code, pocket, slot }` (a window an item opened: the item must still be there at use) | plan D133 |
| `npc` is the NPC whose dialog opened it (`None` for an item's window); `version` the content version it was opened or listed under (a shop listing older than the shop's content is listed again before a buy, 7.4) | plan D133, D135 |
| The request that opens a window sets it, **replacing** the one open; leaving the map closes it (`LeftMap`); leaving the world drops the player | plan D133 |
| Nothing holds movement: moving away closes nothing on the client; every request the window allows checks it **at use**, with its NPC still at hand (`Ctx::npc_in_reach`: same instance, alive, within reach) | plan D133; reference: no reach checks (a defect not copied) |
| Not saved; recorded (format 13: `window=`, [`../toolkit/recorder.md`](../toolkit/recorder.md)) | plan (Persistence) |

## 3. The kinds that open a window

| Button | Window | Source |
|---|---|---|
| `n_run 2 <arg> 2 <npc>` | `wopen 1 0` (upgrade) | reference (the upgrade NPC run handler) |
| `n_run 10 <arg> 2 <npc>` | `wopen 3 0` (jewellery) | reference (the jewellery run handler) |
| `n_run 12 <code> 2 <npc>` | `wopen <code> 0`, only for a `<code>` the NPC's dialog has a button for (a code outside 0–255: nothing) | reference (the open-window run handler: any code the client names, a defect not copied) |
| `n_run 14 <arg> 2 <npc>` | `wopen 27 0` and the recipe list: the shops system (7.4), which records `Npc { code: 27 }` the same way | plan D137 |

Each is registered by the npcs system with `needs_npc: true`, so the reach check and the offer check (the NPC's
dialog or its shop sign's services) of [`dialogs.md`](dialogs.md) §3 run first.

## 4. Open questions

1. **Closing a window from the client.** The client closes its windows without telling the server in any packet the
   sources read; the record stays until replaced or the map is left. Harmless: each use checks it again.
