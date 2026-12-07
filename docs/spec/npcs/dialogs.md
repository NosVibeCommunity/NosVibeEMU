# NPC dialogs

Task 7.3 (`docs/plan/phase-7.md`, D131, D132, D134): talking to an NPC and the buttons of its dialog. Code:
`crates/systems/npcs` (`talk`, `run`, `commands`), `crates/game-api/src/ctx.rs` (`Ctx::npc_at_hand`,
`Ctx::npc_in_reach`, `Ctx::npc_dialog`, `Ctx::dispatch_npc_run`), `crates/game-api/src/registry.rs`
(`Registrar::npc_run`), `crates/packets/src/npcs`, the sign in `crates/systems/monsters/src/listing.rs`. The windows
the buttons open: [`windows.md`](windows.md).

Sources are named per rule: **plan** (the decision), **reference** (the reference server), **client** (the client's
`npctalk.dat`), **ours** (a choice made here, with its reason).

## 1. Packets

| Packet | Direction | Fields | Source |
|---|---|---|---|
| `npc_req <entity kind> <id>` | C→S | the entity clicked: `2` an NPC (its client ID); `1` a player's shop | reference (`npc_req` client packet) |
| `npc_req 2 <id> <dialog>` | S→C | the NPC's client ID, the dialog the client draws from `npctalk.dat` | reference (the NPC dialog packet) |
| `n_run <kind> <arg> [<entity kind> <id> [<confirmation>]]` | C→S | a button of a dialog (`n_run <kind> <arg> 2 <npc>`), or an answer the server asked for (the mate window's `n_run 4 <action> 3 <mate>`) | reference (`n_run` packet: run type, argument, visual type, NPC ID, confirmation) |
| `shop 2 <id> 1 <menu> <sign> <name>` | S→C | the sign over an NPC with a shop: `menu` and `sign` (the client's `shoptype.dat`) from `shops/<map>.toml`, the name to the end of the line. A click on the sign opens the sign's shop window on the client, as a dialog's `shopping <sign>` does | reference (the NPC shop packet; the map listing sends it after the NPC's `in`); client (`npctalk.dat`'s `shopping <n>` are the signs of `shoptype.dat`) |

## 2. Talking (`npc_req`)

| Rule | Source |
|---|---|
| An NPC (`npc_req 2 <id>`) answers only when it is **at hand**: the player is in the world on a map, alive (HP above 0), and the NPC of that client ID stands on the player's map instance within **reach**: the octile distance (truncated, `rules::position::octile_distance`) at most `world.toml` `[economy] npc_reach` (5) | plan D132; reference: no check here (a defect not copied); its NPC shop's buy check measures 5 |
| The answer is `npc_req 2 <id> <dialog>`, the dialog the NPC shows (`Ctx::npc_dialog_id`: its placement's `dialog`); then `Event::NpcTalked { player, npc }` | reference (the NPC dialog packet); plan D131 (the event, for Phase 9's talk objectives) |
| An NPC without a dialog (placed by hand, or its placement names none) says nothing and raises nothing | reference (no packet without a dialog) |
| A player's shop (`npc_req 1 …`) and every other entity kind: nothing (Phase 8) | plan |
| The reference's special NPCs (miniland owners, cannons, mining, on-map teleports, miniland producers) and the quest dialog it shows while a quest runs are later phases. **The dialog an NPC shows is chosen in one place** (`Ctx::npc_dialog` and `Ctx::npc_dialog_id`, in `game-api` so the shops and upgrades systems check their requests against the same dialog): Phase 9 extends it there | plan D131; ours: the plan put the choice in `systems/npcs`, but systems cannot call each other, and every system that checks a dialog must see the same one |

## 3. Buttons (`n_run`)

| Rule | Source |
|---|---|
| `n_run` is the npcs system's; each kind is a registration (`Registrar::npc_run(kind, NpcRun { needs_npc, handler })`, one per kind, a second refused like a packet header). An unknown kind does nothing | plan D134; reference: its handler container (one per run type, an unknown one logged) |
| A kind **from a dialog** (`needs_npc: true`) runs only when the line names an NPC (entity kind `2` and an ID), that NPC is at hand (§2), and it **offers** `n_run <kind> <arg>` (`Ctx::npc_offers_run`): a button of its dialog (`dialogs.toml`, imported from `npctalk.dat`), or a service tab of its shop's window: the sign of its shop (`shops/<map>.toml` `sign`) has the service that sends it (`[[sign]]`, imported from `shoptype.dat`; `content::SERVICE_RUNS`: 4 upgrade `n_run 2`, 6 rarity `12 7`, 10 jewellery `10`, 12 sum `12 8`, 13 and 21 production `14`, 20 specialist upgrade `12 9`, 45 perfection `12 41`). Its handler gets the NPC | plan D131, D132; client (`shoptype.dat`: the upgrade, rarity, sum and specialist windows are tabs of the shop window, which is why `npctalk.dat` has almost no `n_run 2`, `10`, `12`; council P7A N1); reference: neither check (so its `n_run 12` opens any window the client names: a defect not copied) |
| A kind **not from a dialog** (`needs_npc: false`: the mate window's `n_run 4`) runs as sent; its handler checks what it needs | plan D134; reference (the mate handler) |
| The handler runs as its own system (`Ctx::dispatch_npc_run`): its content view, timers and pins are its own. A panic in it is contained in the npcs system's call (its scope names `npcs`) | ours (the registry's second level, D134) |
| Refused requests answer nothing (the client sent what its own dialog cannot); the engine counts them as refused packets | plan D131 |
| Kinds of Phase 7: `2`, `10`, `12` (windows, here), `14` (crafting, the shops system: task 7.4), `4` (mates, the companions system). Every other `npctalk.dat` kind answers nothing until its system exists | plan D133, D151 |
| A reload that removes a button or a service refuses the next request that needs it (`Dialogs` and `Shops` read at use) | plan (the reload table) |

## 4. The shop sign

| Rule | Source |
|---|---|
| An NPC whose placement has a shop (`shops/<map>.toml`, with or without tabs: a sign-only shop shows its sign too) gets `shop 2 <id> 1 <menu> <sign> <name>` right after its `in`: in a map join's listing and when it comes to life | reference (the map listing; the NPC shop packet) |
| A reload that adds, removes or changes a shop redraws each living NPC of it for its instance: `out`, its `in` without the appearing effect, its new sign (none for a shop removed: the client has no packet that only takes a sign down, `out` and `in` do) | plan (the reload table: `Shops`, signs re-sent); ours (the redraw) |
| The sign is sent by the monsters system, which lists the NPCs (`in 2`), not presence as the plan says: it must follow the NPC's own `in` | ours |

## 5. `npc.inspect <npc>`

A game master's view of an NPC placement, from the shard where one of its NPCs stands (`Reach::Find`): its map,
instance, client ID, vnum, cell, dialog (and whether `dialogs.toml` has it), the dialog's runs and shop tabs, its
shop (name, menu, sign, item and skill counts, the sign's services from `shoptype.dat`) and its recipes (at the placement, then by its vnum). JSON; `NotFound`
when no NPC of the placement stands on the shard. *Plan (GM commands).*

## 6. Tests

`crates/systems/npcs/tests/main.rs` (in and out of reach, a player's shop, an absent NPC; every refusal of a
button; windows recorded), `crates/game-api/tests/main.rs` (`shared_headers_take_one_handler_per_kind`),
`crates/testkit/tests/cases/budgets.rs` (`npc_request_allocations`: 0), the probe's activity (talks to an NPC), and
`scenarios/npcs/{talk,windows}.luau`.

## 7. Open questions

1. **Taking a sign down.** No source shows a packet that removes an NPC's sign alone; a reload that removes a shop
   redraws the NPC (`out`, `in`). The owner's play test can tell whether the client keeps a stale sign otherwise.
2. **Reach while sitting or transformed.** No source restricts talking while resting or transformed; ours does not.
3. **`npc_req` while invisible.** The reference does not check it for NPCs; ours neither.
