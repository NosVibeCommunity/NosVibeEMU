# Phase 7: the item systems, NPC dialogs and shops

Detailed plan for item 7 of the roadmap ([plan](../plan.md) §14). Status: **planned**. The owner reviews the finished
phase (spec and code together) in the `dev → main` review (D13). Decisions D131–D152 are at the end; the ones marked
*brain* are proposals for that review. The owner sleeps while this phase runs: the owner questions at the end are
answered by the brain's recommendation until the owner says otherwise.

## Goal

At the end of Phase 7 the items of a character change the way they do in the game, at NPCs and with items, and no
change can be lost or doubled:

- a player talks to an NPC (`npc_req`), sees its dialog, and opens what the dialog offers: a shop, the upgrade window,
  the jewellery window, a crafting list; the server checks every request against the NPC's own dialog (the client's
  `npctalk.dat`) and the distance, never against what the client claims;
- NPC shops sell items and skills and buy items back, with the official prices, the dignity tax, reputation prices,
  stack and gold limits; crafting makes items from recipes at NPCs and from producer items;
- every upgrade the sources implement works with its materials, gold, rates and outcomes: equipment upgrade, rarity
  (gambling with amulets and scrolls), the glove and boot sum, partner conversion, perfume, cellons, shell
  identification, applying and removing shells, the shell upgrade, rune carving, tattoos (learning, upgrading,
  removing, changing), specialist upgrade to +20 with its scrolls, specialist perfection, wings;
- an attempt that can destroy or ruin is **stored before the client sees its outcome**; every gold and item change is
  in an append-only audit log, and an audit command checks a character against it;
- items are used (`u_i`): potions, specialist point items, cards and costumes worn from their pockets, the scrolls,
  pearls, erasers and solvents of the systems above;
- every roll comes from the shard's seeded generator, every rate and price is content, and scenarios force outcomes.

Out of scope (D151): fairy upgrade, fairy enchantment and fairy creation (the owner's, later: a clean seam, below);
the pet trainer upgrade; partner card fusion (owner question 3); costume fusion and card costumes; boxes, relics,
cella refiners and snacks; the bank, warehouse, teleport and respawn dialogs and every other `n_run` kind not listed
in "NPC dialogs"; quest dialogs (Phase 9); the custom systems of the reference servers (fast-upgrade NPCs, pity,
upgrade event bonuses).

## Sources

- The code as it is (`495db41`):
  - `crates/world/src/items/instance.rs` (`ItemInstance`, `Lines` boxed: shell, runes, cellons, fairy rate, card
    progress), `inventory.rs` (moves, tattoos), `events.rs` (`ItemEventKind::{Created, Destroyed, Changed, Tattoo}`,
    `source`, `detail`); `crates/world/src/progress.rs:140` (`Earned`: gold, experience); `crates/world/src/rng.rs`
    (the shard's xoshiro generator); `crates/world/src/npcs.rs` (`Npc`: no dialog or shop state);
    `crates/world/src/player.rs` (624 of 640 bytes, `docs/spec/toolkit/budgets.md`);
  - `crates/shard/src/sequence.rs:438` (`save`: one whole snapshot per version), `crates/shard/src/message.rs:141`
    (`SaveDone`: `Ok` for *durable* and for *superseded* alike), `crates/shard/src/record/format.rs:102` (format 12);
  - `crates/game-api` (`registry.rs:280`: **one handler per header**; `n_run` is the companions' (`systems/
    companions/src/lib.rs:80`, kind 4 only), `guri` presence's (`systems/presence/src/lib.rs:69`, emotes); `ctx.rs`
    (`rng`, `new_item_id`); `event.rs` (`ItemChanged`, `TattooChanged`, `HealRequested`));
  - `crates/content-kinds/src/kinds/` (`item.rs`: `price` `:41`, not sellable `:216`, `price_in_reputation` `:238`,
    `heroic` `:70`, cellon slots `:104`, `use` effect `:116`; `skill.rs` `cp_cost`; `spawn.rs:51` `NpcSpawnDoc` with
    `dialog`; `upgrade.rs`: shells, runes, cellons, tattoos with no costs or rates; `specialist.rs`; `format.rs`:
    format 4; `reload.rs`: 19 kinds);
  - `crates/systems/inventory/src/{commands,rarity,equip}.rs` (`$item` and the rarity bonus roll), no `u_i`;
    `crates/systems/specialists` (card progress, transformation, the sheet source with perfection read as 0);
  - `crates/persistence` (migrations 0001–0005; `ItemLines::VERSION` 2 `item.rs:179`; `CharacterExtra::VERSION` 4;
    `gold`, `reputation` columns; dignity in `extra`); `tools/importer` (`reference-data`, `upgrades`, `game-data`).
- The specs this phase extends or settles: `docs/spec/items/*` (instances question 2: upgrade maxima; equipment
  question 1: wearing from the card and costume pockets; packets), `docs/spec/specialists/{cards,points}.md` (stones,
  perfection, wings look, levels above 100), `docs/spec/stats/sheet.md`, `docs/spec/world/{saves,visibility,entry,
  packets,emotes,movement}.md` (the open shop, the shop sign), `docs/spec/monsters/entities.md` (NPCs),
  `docs/spec/content/{format,import,reload}.md` (`import.md:404`: `item_shop` 87, `skill_shop` 3 not converted),
  `docs/spec/characters/data.md`, `docs/spec/toolkit/*`.
- **Reference behaviour** (`AGENTS.md` §1.1; never named here). The main reference server: `npc_req`, `n_run` and its
  run types, `wopen`, `shopping`/`n_inv`/`buy`/`sell`, the skill shop, `m_list`/`pdtse`, `up_gr` and every type it
  routes, `u_i` item handlers (shells, pearls, erasers, perfume, wings, sigils), `guri` 204 and 205, the tattoo and
  carving handlers, the gold packet and limits. **For the shell upgrade only**, the second reference server the
  owner named (owner, 2026-12-06: compatible with our shells): `up_gr 104`, its four modes, line weights, `su_suc`,
  solvent and purifier.
- **Reference data** (D69: converted once, then ours): NPC shops and skill shops (the placements' `item_shop`,
  `skill_shop`, `price`), recipes, the upgrade tables (`upgrade_normal_item`, `upgrade_phenomenal_item`, `gambling`,
  `item_sum`, `perfume`, `cellon`, `carve_rune/*_upgrade`, `tattoo/*`, `sp_upgrade`, `sp_perfection`,
  `sp_upgrade_buff`), the gold limit. The shell upgrade's table comes from the second reference server's content
  (`shell_upgrade_configuration.yaml`: premium scroll bonuses, per level fail, ruin, gold, materials; brain found it
  on the owner's machine, 2026-12-06: owner question 2 settled).
- **The client** (official: it wins where the references differ): `npctalk.dat` (each dialog's buttons and the packet
  each sends: `n_run <kind> <arg>`, `shopping <tab>`, `n_talk` pages the client turns itself), `shoptype.dat` (the
  shop signs), the item and client texts. The texts settle two points: "Dragon Card Protection Scroll … a specialist
  card of level 15-19" (upgrades above +15 are official) and "Shell Upgrade", "Shell Upgrade Solvent", "Purifier",
  "Protection Scroll" (the shell upgrade is official; client texts 4962–4986, 12736–12862, items 13447–13449).
- **Reference defects not to copy** (the spec names each, so a reviewer does not "fix" ours back): no distance check
  on `npc_req`, `n_run`, `shopping`, `sell`, `pdtse` and `up_gr`; `n_run 12` opens any window the client names;
  selling without an open shop; equipment bought with amount `n` charged `n` times for one item; the heroic upgrade
  table loaded and never read; gambling that rolls rarity 8 on normal items, lowers rarity for free in increase mode,
  and lowers a heroic 8 to 7; the cellon chance test that always passes and the attempt that takes gold with no
  answer; shell identification on any item that is not a shell; the event bonus added to success without leaving
  fail its share; perfection values pushed past 50; the free scrolls taking any card's souls; rune carving that
  crashes or spins when every rune is at its top; partner card fusion that crashes on a neutral card; no audit of
  any upgrade, purchase or craft (their events have no handler); saves only every 15 s, so an outcome shown can be
  lost.

Each task writes the spec part it implements, with the source of every rule: `docs/spec/npcs/{dialogs,windows}.md`,
`docs/spec/shops/{shops,crafting}.md`, `docs/spec/economy/{durability,audit}.md`, `docs/spec/items/use.md`,
`docs/spec/upgrades/{equipment,rarity,jewels,shells,runes,tattoos,specialists}.md` (all new), and additions to the
specs listed above.

### What the code already settles, and what it lacks

1. **Settled.** Items with numbers, lines and events; the versioned whole-character save in one transaction with its
   item events, stale saves writing nothing; the shard's seeded generator; NPCs on maps with their placement's
   dialog id; shells, runes, cellons and tattoos as content and on the sheet; card progress; `$item`, `$shell`,
   `$runes`, `$cellon`, `$tattoo`; gold, reputation and dignity on the character.
2. **Lacking: talking to NPCs.** No `npc_req`; `n_run` is the companions' alone; no record of what an NPC offers;
   no open window. D131–D133.
3. **Lacking: using items and the second level of dispatch.** No `u_i`; `guri` and `n_run` cannot be shared. D134.
4. **Lacking: the economy core.** No gold log, no gold limit, no way to hold an answer until a save is stored (and
   `SaveDone` cannot tell *stored* from *superseded*). D140–D143.
5. **Lacking: every upgrade.** No costs or rates in the content; `Lines` has no fixed mark, charges, ruin, shell
   weights, perfection or destroyed card. D144–D149.

## NPC dialogs

### What an NPC offers (D131)

- **The dialog is the client's.** The placement's `dialog` (already content) names a dialog of `npctalk.dat`; the
  client draws its pages and buttons; a button sends `n_run <kind> <arg> <entity kind> <npc>`, `shopping <tab> …
  <npc>`, or turns a page (`n_talk`, never sent). The server never sends menu text.
- **The importer reads `npctalk.dat`** (`importer game-data`, like every client file, not once) into `dialogs.toml`:
  per dialog id, the set of server actions its buttons send (`run = [[14, 0], [2, 0]]`, `shopping = [3]`). Pages and
  texts are not kept.
- **A request is allowed only if the NPC's dialog offers it**: an `n_run` whose kind and argument are a button of the
  NPC's dialog, a `shopping` whose tab is one, a `buy`/`sell` at an NPC whose shop window is open (below). Kinds
  that do not come from an NPC's dialog (`n_run 4` from the mate window; the reference's other self-sent kinds) are
  registered as such (D134) and skip the dialog check. Unknown or refused: nothing happens, logged at debug (the
  client sent something its own dialog cannot).
- **Phase 9 seam:** quests choose another dialog for an NPC (the reference: the quest's dialog while it runs). The
  choice is one function of `systems/npcs` that Phase 9 extends; `Event::NpcTalked { player, npc }` is raised after
  every answered `npc_req`, for talk objectives.

### Talking (D132)

- `npc_req <entity kind> <id>`: an NPC of the player's instance within reach (**5 cells**, octile distance truncated;
  content `[economy] npc_reach`, reference: the NPC shop's buy check) answers `npc_req 2 <id> <dialog>` (the
  placement's dialog; an NPC without one says nothing). A player target (`npc_req 1`) is the player shop of Phase 8:
  ignored. The reference's special NPCs (cannons, mining, miniland, on-map teleport) are later phases.
- **Distance is checked on every request that names an NPC** (`npc_req`, `n_run`, `shopping`, `buy`, `sell`,
  `pdtse`, `up_gr` at an NPC window), at use: moving away closes nothing on the client, and the next request is
  refused. Dead, or in an exchange (Phase 8): refused.

### Windows (D133)

- **An open window** is the server's record of what the player may do next: `Interaction { npc, window, version }`
  in one boxed option on the player (`Player.interaction: Option<Box<Interaction>>`, 8 bytes; it also holds the
  durable answer, D141), set by the request that opens it, replaced by the next, cleared on leaving the map.
  `window` is one of: shop (items, skills), upgrade (`wopen 1`), jewellery (`wopen 3`), a window `n_run 12 <arg>`
  opens (`wopen <arg>`: rarity 7, sum 8, specialist upgrade 9, specialist perfection 41, the scroll variants), crafting
  (`wopen 27` with `m_list 2`), or an item's window (D134).
- **The `n_run` kinds of this phase** (reference run types, each a test): 2 upgrade window; 10 jewellery window; 12
  open the window its argument names, only if the dialog has that button (not the reference's any window); 14
  crafting list. `shopping <tab>` opens the shop. Everything else in `npctalk.dat` is answered by nothing until its
  system exists (D151).
- A window the client opens itself from an item (the protection scrolls, the shell upgrade scrolls: "double-click
  this scroll to open the window") needs no NPC: the attempt checks the item instead (D145).

## Item use (D134)

- **`u_i`** (reference: its item-use packet) is the inventory system's: the item at the pocket and slot, its
  definition's `use` effect, then a handler registered for that effect (`Registrar::item_use(effect, handler)`,
  contract, one per effect; duplicates refused like packets). Without one: the reference's "cannot use" answer.
- **Built here:** wearing a card or a costume from its pocket (Phase 4's `wear` rules, `equipment.md` question 1);
  recovery potions (HP, MP, both: `HealRequested`, the reference's cooldown) and specialist point items (the pools,
  D109); and the items of the upgrade systems (D145–D149: shells, pearls, erasers, perfume, solvents, purifier,
  anvil, hammer, tattoo pattern scrolls, wings, sigils, dragon gems). Food, snacks and boxes are later (D151).
- **A second level of dispatch** for the three shared headers (contract, `game-api`): `Registrar::npc_run(kind,
  NpcRun { needs_npc, handler })` (the npcs system owns `n_run`; companions re-register kind 4 with `needs_npc:
  false`), `Registrar::guri(kind, handler)` (presence owns `guri` and re-registers its emote kinds; upgrades add 204
  and 205), `Registrar::item_use`. `up_gr` stays one header of one system (D144).

## Shops and crafting

### Shops (D135, D136)

- **Content** (`shops/<map>.toml`, keyed by the NPC placement like `spawns/`): an item shop (`name`, `menu` kind,
  `sign` from `shoptype.dat`, tabs of rows: item, amount, rarity, upgrade, design, `price` override) or a skill shop
  (tabs of skills). Converted once from the placements' `item_shop` and `skill_shop` (D69); the reference's "both
  kinds on one NPC" keeps the skill shop, as its loader does.
- **The sign:** `shop 2 <id> 1 <menu> <sign> <name>` with the NPC's `in` (at join and when it comes to life); a
  reload re-sends it (D150).
- **Listing:** `shopping <tab> … <npc>` → `n_inv 2 <npc> 0 <tax> <rows>` (equipment `type.slot.vnum.rarity.upgrade.
  price.0.0`, others `type.slot.vnum.-1.price`; skills `n_inv 2 <npc> 0 <0|1> <skills>`, the class's only on a class
  tab). The window records the content version it was listed under.
- **Buying** (`buy 2 <npc> <slot> <amount>`): the shop window open at that NPC within reach; a listing older than the
  shop's content is re-sent and the buy refused (a reload moved the rows: ours, not the reference's per-player price
  memory); amount 1 to the item's stack size (equipment 1, **charged once**); price `(row price or item price) ×
  amount × tax`; reputation-priced items cost reputation, roll their rarity and are bound (owner question 4); room
  for all of it or refused; gold and item change together with a `created` event and a gold event (D142). `smemo`.
- **Tax** (`n_inv`'s tax field): the reference's dignity factors (dignity rank 3 ×1.1, 4 ×1.2, 5 and 6 ×1.5; Act 4's
  later), content `[economy] tax`. Shown and charged alike (not the reference's two tables).
- **Skills** (`buy 2 <npc> <skill> <amount>`): the reference's order of checks (in this shop, not transformed, no
  skill on cooldown, not learned, gold, class points by job level (`cp_cost`; the reference's CP rule), passives by
  level and their higher rank, actives by class and job level, an upgrade skill needs its base; replacing an upgrade
  asks first). `sell` of a skill forgets it, no refund; basics and passives are not sold.
- **Selling** (`sell … <pocket> <slot> <amount>`): only with a shop window open at an NPC within reach (not the
  reference's anywhere); not an item marked not sellable or priced in reputation, not worn; unit price `max(1, price /
  20)`, the full price for items of the sell kind (reference); refused when the gold would pass the limit (`[economy]
  max_gold`, 1,000,000,000, reference). No buy-back (none in the sources). `destroyed` event (source `npc shop
  <vnum> sell`) and a gold event.

### Crafting (D137)

- **Content** (`recipes.toml`): `[[recipe]]` with the result (item, amount), the producer (an NPC placement, an NPC
  vnum, or a producer item), the materials (item, amount). Converted once from the reference's recipe files.
- **Opening:** `n_run 14` at the NPC → `wopen 27 0` and `m_list 2 <results> -100` (placement first, then the NPC's
  vnum, reference); a producer item's `u_i` → `wopen 28 <slot> 0` and `m_list 2 …`. Miniland objects are later.
- **`pdtse <type> <vnum> …`**: the window open (that NPC within reach, or the producer item still in its slot);
  type 1 answers the recipe (`m_list 3 <amount> <material amount>… -1`); otherwise every material held and room for
  the result, then materials `destroyed` and the result `created` (source `craft <recipe>`), `pdti`, the message,
  `shop_end 0` for an item recipe. Crafting always succeeds (reference). Heroic results take the recipe's rarity
  (content; the reference's random 0–9 is out of our range, spec question).
- Crafting and shops are **write-behind** (plan §9): a lost save loses the gold and the item together.

## The economy core

### One gold path and the gold log (D140)

- Gold changes only through `Progress::change_gold(delta, source, detail)` (world): refused past `max_gold` or below
  0, so every caller decides what a refusal means (a sale refused; a pickup leaves the coins on the ground,
  reference: clamps). It logs a **gold event** and marks the progress changed.
- **`gold_events`** (migration 0006, contract): character, `at`, `delta`, `balance` after, `source`, `detail`
  (jsonb), `save_version`, `seq`, unique `(character, save_version, seq)`; written in the character's versioned save
  exactly like `item_events` (carried by every snapshot until the newest is stored, `ON CONFLICT DO NOTHING`). The
  memory store and the shared repository suite gain it.
- **Every source** is named (`npc shop 3 buy`, `upgrade equipment`, `pickup`, `command player.gold by 7`, …); item
  events of one action share its source and save version, so an audit can join them.

### Durable before success (D141)

Plan §9: "upgrades that can destroy items are durable before the client sees success". Here: **every attempt of
the upgrades system** (D144), success or not, since each spends gold and materials and many destroy or ruin.

1. The handler checks, spends, rolls and applies the outcome to the world as any change, and writes its answer
   (`eff`, `msg`, `say`, `ivn`, `shop_end`, `pdti`, `gold`, …) through `Ctx::hold(player)` instead of the session.
   `Ctx::durable(player)` refuses when an answer is already held (the "busy" message).
2. At the end of the step the shard sends a save at once (`save` with the held mark, outside the base-map gate: like
   items, it saves wherever the player stands) and keeps the held bytes and that version in the interaction box.
3. **Released** when `SaveDone` reports a **stored** version at or above it. `SaveDone` gains the difference between
   *stored* and *superseded* (contract, shard inbox): *superseded* releases nothing (the newer snapshot holds the
   outcome too, and releases when it is stored).
4. **A failed save** (the worker's eight attempts over about 7 s): the player gets one chat line ("saving is
   delayed; the result shows once it is stored": content text), stays busy for upgrades, shops and crafting, plays
   on otherwise; the shard sends the save again every 10 s (content `[economy] durable_retry_ms`) until it is stored,
   the player leaves, or a takeover.
5. **Leaving with a held answer:** the final save carries the outcome; stored, the next login shows it in the
   inventory; not stored, the database still holds the state before the attempt: the attempt never happened and
   the client never saw it. A takeover enters with the newest state the worker knows (`saves.md` §4) and drops the
   held bytes: the new client sees the outcome in its inventory.
6. **The save version rule** needs nothing new: the durable save is an ordinary snapshot with the next version, the
   whole character in one transaction; a later periodic save carries a higher version and the same state, a late
   one is refused as stale (plan §9 sentence made concrete).
7. **Idempotency:** the client sends no request IDs; a reconnect is a new session that reads the stored state. A
   repeated `up_gr` after reconnect is a new attempt on the stored item. Held bytes are never sent to another
   session.

The other systems' outcomes (shops, crafting, potions) stay write-behind. Trades, bazaar, mail and warehouse
(Phase 8) use the same hold.

### Audits (D142)

- `audit.check <character>` (MCP and `$audit`): the gold log's balances chain (each `balance` = the previous one
  plus `delta`, the last equal to the stored gold; history before the table is the first event's starting balance);
  every stored item has a `created` event and no `destroyed`; every item with a `destroyed` event has no row; each
  `changed` event's detail names the values after it. JSON with the first mismatch. Nightly, the bot soak runs it on
  every bot (plan §13.2 conservation checks).
- Item event details of an attempt: the roll, its range, the outcome, the values before and after
  (`{"roll": 4231, "of": 10000, "outcome": "fixed", "upgrade": [5, 5]}`).

### Rolls (D143)

- Every roll draws from the shard's generator (`ctx.rng()`), in a fixed order per attempt that the spec writes down
  (outcome first, then the draws of lines or values), so a recording replays it.
- **Forced outcomes for tests:** `upgrade.force <outcome> [count]` (development mode only, D32) makes the player's
  next attempts take that outcome without drawing (`success`, `fail`, `fixed`, `destroy`, `ruin`, `downgrade`, and
  for draws a value); recorded like any command. Scenarios use it; the simulator's unforced runs stay seeded.
- Rates are content in parts of 10,000 (reference), each table's rows summing to at most 10,000, success being the
  rest.

## Upgrades

### One system, one packet (D144)

- `systems/upgrades` (new) owns `up_gr <type> <pocket> <slot> [<pocket 2> <slot 2> <pocket 3> <slot 3>]` (reference
  layout; some types read a field as a flag) and the `guri` and `u_i` kinds of its items. A table maps each type to
  its handler and to what may open it: an NPC window of a kind within reach, or an item held (scroll variants). A
  type outside the table, or with the wrong window: nothing (the "end dancing" `guri 6 1 <id> 0` as the reference).
- Each handler follows one shape: **check** (every refusal before anything is spent, each with its message and the
  `guri`), **spend** (gold through D140, materials and scrolls as `destroyed` or `changed` events), **roll** (D143),
  **apply**, **answer** through the hold (D141). Partial spending never happens: a refusal after spending is a bug.
- The reference's `shop_end` kinds (0 player, 1 NPC window, 2 item window) close the window as it does.

### The item's new values (D145)

`Lines` gains, stored in `items.lines` version 3 (no migration; version 2 reads with none of them):

| Value | For | Source |
|---|---|---|
| `fixed` | equipment that rolled "fixed": cannot be upgraded without the reinforcement amulet | reference |
| `charges` | amulets and other items with uses (`bf` card 62 shows them) | reference |
| `runes.ruined`, `runes.solvent_used` | a carving that ruined the item; a solvent already used | reference |
| `shell.weights` (0 to 2 per line), `shell.last` (the line last raised), `shell.solvent_used` | the shell upgrade | second reference |
| `specialist.destroyed` (not the reference's rarity −2), `specialist.perfection` (count, eight values), `specialist.gem_element`, `specialist.wings_look` | cards | reference |

An item with lines still never stacks. `e_info`, `eqinfo` and `slinfo` send the new values (the reference's fields:
`slinfo` 30 destroyed, 35–43 perfection, 44 gem element, 45–47 wings).

### Equipment, rarity, the sum, conversion, perfume (D146)

| System | Packets | Rules (reference unless said) | Data |
|---|---|---|---|
| **Upgrade** +1 to +10 | `up_gr 1` (no protection), `20` (scroll 1218), `43` (gold scroll 5369: gold and cella halved) | main weapon, secondary weapon, armour; below +10; a fixed item only with the reinforcement amulet worn (one charge); soul gem below +5, complete soul gem from +5, cella, gold; outcome success, fixed (not on a fixed item: its share goes to fail), fail: **destroyed** without protection, kept with it; `eff 3005`/`3004`, the +10 shout; **heroic items use the heroic table** (the reference never reads it) | `upgrades/equipment.toml` `[[upgrade]]`, `[[upgrade_heroic]]` |
| **Rarity** | `up_gr 7` (with `qna` confirmation when unprotected), `21` (scroll) | gold 500, cella 5; success by rarity; the new rarity from the weighted table, **at most 7 on a normal item, 8 on a heroic one**; increase-mode amulets raise by one and never lower; with a scroll the new rarity applies only if higher; failure: destroyed, kept with a scroll, an amulet charge spent; the rarity bonus rolled again (the shared function, moved to `rules`); heroic amulets only on heroic items and the reverse | `[rarity]` |
| **Sum** | `up_gr 8 <pocket> <slot> <pocket 2> <slot 2>` | two gloves or two boots, upgrades summing below 6; sand and gold; success: the left gains the right's upgrade + 1 and its four resistances, the right is destroyed, `pdti 10` with the **left's** slot; failure: both destroyed; every refusal answered (not the reference's silent ones) | `[[sum]]` |
| **Partner conversion** | `up_gr 0` | the reference's partner item conversion (the item becomes its partner version; the table of versions is content) | `[[partner_conversion]]` |
| **Perfume** | `u_i` → `guri 18 1` → `guri 205` | an item bound to another character, bound again to the user for perfume and gold by level band, heroic flag and rarity (the reference's heroic override is a content row, `Assumed`) | `[[perfume]]` |

Rates and materials of `+11` to `+13` (official, Phase 4's maximum) are not in any source: owner question 1.

### Cellons (D147)

`n_run 10` → `wopen 3`; `up_gr 3 <jewel pocket> _ <jewel slot> _ 1 <cellon slot>`: a necklace, ring or bracelet; a
cellon of level at most the jewel's highest; fewer lines than its slots; gold by cellon level (700 to 134,900); success
by the number of lines held (85, 75, 65, 50, 40, 30 %), **tested as a real chance** (the reference's always passes);
the new line draws an option of that level not already held (an option held counts as a failure, reference) and a
value in its range; the cellon is spent either way. The cellon eraser clears every line. Data: `cellons.toml` gains
`[[cost]]` and `chances`.

### Shells (D148)

| Action | Flow | Rules |
|---|---|---|
| **Identify** | rainbow pearl `u_i` → `guri 18` → `guri 204 <pocket> <slot>` | **only an unidentified shell** (not the reference's any item); pearls `level / 10 + rarity` (reference); the lines drawn from `shells.toml` `[[draw]]` (Phase 4's rules); a rarity without a draw table cannot be identified |
| **Apply** | shell `u_i` → `qna #u_i^…` → `u_i … 1` | not bound to another (perfume first); the item's rarity at least the shell's; not heroic; shell level at most the item's level; an item with lines loses the shell one time in two (reference, rolled); a secondary weapon drops the reference's four effects; the item bound; `guri 17 1` and one line message per line |
| **Remove** | magic eraser `u_i` | every shell line removed, runes kept |
| **Upgrade** | a scroll `u_i` → `guri 12 118 <mode>`; `req_info 14 <slot>` → `su_suc 1 …`; `up_gr 104 <pocket> <slot> <mode>` (0 normal, 150 premium, 151 powerful, 152 divine) | heroic main weapon, secondary weapon or armour of the user (exclusive items bound to another refused: client text 12862); every line filled; one weighted line per category; total weight at most `2 × (highest grade + 1)`; gold and the mode's scroll always spent, materials by the table; premium and powerful protect from the downgrade, powerful adds chance, lowers gold and may keep the materials, divine always succeeds; success raises one eligible line's weight by one (`su_suc 2`), the item bound; downgrade lowers the last raised line. A line's value on the sheet is `value + weight × bonus` (the option's `upgrade_bonus`, content) |
| **Solvent**, **purifier** | `u_i` | solvent: the last raised line down one, once until the next upgrade (client text 12747); purifier: every weight to 0 |

The shell upgrade's table (`shells.toml` `[[upgrade]]`: per total weight fail, downgrade, gold, materials;
`[upgrade_modes]`) is converted once from the second reference server's `shell_upgrade_configuration.yaml`
(owner question 2, settled by the brain: the file was found).

### Runes and tattoos (D149)

- **Runes** (main weapon; armour): `up_gr 83 1 _ <slot>` normal, `84` premium (gold halved, `+chance`), `86`
  fortune scroll (+500), `91` super premium; `… 2 …` removes (the hammer). Not bound to another; the content's
  minimum item level and heroic mark; not ruined; below +21. Gold and materials by step; outcome success (`+1`, the
  next line drawn by Phase 4's carving rules, `ru_suc`), fail, **ruin** (unless protected: the scroll spent, the
  materials spent one time in two, reference). Anvil repairs a ruin, hammer resets to +0 without lines, solvent
  lowers one level and the newest line, once. The draw stops when every line is at its top tier (no spin).
  Data: `runes.toml` `[[step]]` (fail, ruin, gold, materials), `[scrolls]`.
- **Tattoos**: learn `up_gr 81 <pocket> <book slot>` (not transformed; at most two; gold and materials; a random
  design of the book that the player does not have, at level 0); upgrade `up_gr 82 1 <cast slot>`, protected `85`
  (scroll 5815); gold and materials always spent; fail, **downgrade** by one unless protected or at 0; never
  deleted; at +9 the shout; remove: `82 2 …` with the remover; `tchange` changes the pattern with its scrolls.
  `TattooChanged` and the sheet as today. Data: `tattoos.toml` `[learn]`, `[[step]]`, `[change]`.

### Specialist cards (D138, D139)

- **Upgrade +1 to +20** (`up_gr 9` plain, `25`/`26`/`90` with the scroll the server picks, `35`/`38`/`42` the free
  card scrolls; the sigil item `u_i` below +15): card level by range (21, 41, 51), gold, angel feathers, full moon
  crystals, the souls of the card's group, the range's scroll (lower 1363 to +10, higher 1364 to +15, dragon 9287 to
  +20; a limited copy first); success by level, **destroy** (`specialist.destroyed`: the card stays in the pocket,
  unwearable, shown destroyed, not the reference's rarity −2), otherwise nothing; souls spent unless protected;
  the server-wide shout from +15. The free scrolls take only their own items (not the reference's any souls).
- **Above +15:** the point cap 105, 110, 115, 120 at +16 to +20 (reference; `specialists.toml`), the cost and effect
  rows above level 100 (`points.md` question), the buffs 4516–4518 at +18 to +20 while transformed, and at +20 the
  dragon blessing: the gem element item (9288–9291) sets `gem_element`, the blessing card (942–946) by element
  applies while transformed; its hit effect is a special only if its BCards do not decode (plan §8.4).
- **Perfection** (`up_gr 41`): not a partner card, not destroyed, below 100 perfections; gold and stones of the
  card's group by range; success by range; the points (1 to 5 by range) to one value drawn by weight (attack,
  defence, element, HP/MP 4; the four resistances 1), **a value at 50 or more is not drawn and none passes 50**; the
  sheet reads them (`SpDamage` × 10 damage, `SpDefence` × 10 defence, element, `SpHP` × 100 HP and MP, the
  resistances: D110's source, now not 0). Stones and costs per card group in `specialists.toml`.
- **Wings:** a wings item while transformed with a card at +1 or more (`qna`, then `u_i … 3`) sets the card's wings
  design and its buff (Phase 6's table); the random, retro and mecha items set only the look (`wings_look`) from
  their design ranges (content, not the reference's off-by-one).
- **The fairy seam:** fairy upgrade and enchantment, and the Act 6 fairy creation (`up_gr 50`–`52`), are not in the
  table; the type table is the one place they register, and `Lines.fairy_rate` already holds a fairy's rate.

## Content (D150)

| Kind (`ContentKind`) | Source | Content file | Part |
|---|---|---|---|
| `Dialogs` | `npctalk.dat`, every import | `dialogs.toml`: per dialog id its runs and shopping tabs | `Dialogs` |
| `Shops` | reference data, once | `shops/<map>.toml`: per NPC placement an item or skill shop | `Shops` |
| `Recipes` | reference data, once | `recipes.toml` | `Recipes` |
| `UpgradeRules` | reference data, once | `upgrades/equipment.toml`: upgrade (normal, heroic), rarity, sum, partner conversion, perfume, the protection and amulet items | `UpgradeRules` |

- **New tables in existing files:** `upgrades/shells.toml` (`[identify]`, `[apply]`, `[[upgrade]]`, `[upgrade_modes]`,
  `upgrade_bonus` per option), `runes.toml` (`[[step]]`, `[scrolls]`, minimum level and heroic mark), `cellons.toml`
  (`[[cost]]`, `chances`), `tattoos.toml` (`[learn]`, `[[step]]`, `[change]`), `specialists.toml` (`[[upgrade]]` to
  +20, the scrolls and free scrolls, souls per group, `[[perfection]]`, stones per group, the point caps above +15,
  `[upgrade_buffs]`, `[blessing]`, wings looks), `world.toml` `[economy]` (`npc_reach`, `max_gold`, `tax`,
  `sell_divisor`, `durable_retry_ms`). The item kind gains nothing: `price`, the sell and reputation flags, `heroic`,
  cellon slots and `use` exist. Format 5.
- **Importer:** `importer game-data` reads `npctalk.dat` (its codec as the other `.dat` files); `importer
  reference-data` converts the shops (with `price`), recipes and the upgrade tables once (D69), with its report
  (rows refused: an item or skill the content lacks is refused, not left out, as `import.md` §10); `importer check`.
- **Validation:** a placement's shop on a placement that does not exist; a shop row or recipe naming an item that does
  not exist; a dialog id a placement names that `dialogs.toml` lacks (warning: the client may still show it); rates
  summing above 10,000; tables increasing where they must (costs by level); materials with amount 0; rarity weights
  of a normal item above 7; a perfection range without stones.
- **Synthetic content:** two NPCs with dialogs (a shop with an item tab, a skill tab and a reputation item; an
  upgrade NPC with the upgrade, jewellery, rarity, sum and card windows and a crafting list), two recipes, small
  tables for every upgrade, a heroic item, a jewel with two cellon slots, a shell, a rune-carvable weapon, a tattoo
  book, the scrolls, amulets, pearls, erasers and solvents.

### Reload (`reload.md` §2 additions)

| Part | Readers and policies | Reconciler | Client packets |
|---|---|---|---|
| `Dialogs` | npcs: ReadAtUse (checked at each request) | none: an open window whose button is gone refuses the next request | — |
| `Shops` | shops: ReadAtUse (a listing older than the part is re-sent before a buy); presence: Reconcile (signs) | a map's NPCs whose shop changed name, sign or existence get `shop` again | `shop` |
| `Recipes` | shops: ReadAtUse | none | — |
| `UpgradeRules`, the cost tables of `Shells`, `Runes`, `Cellons`, `Tattoos` | upgrades: ReadAtUse (an attempt reads one version) | none | — |
| `Shells` (`upgrade_bonus`) | stats: Reconcile (exists for shell values) | sheets of players wearing an upgraded shell dirty | `stat` |
| `SpecialistRules` (perfection effects, caps, upgrade buffs, blessing) | stats, specialists: Reconcile (exists) | transformed sheets dirty; upgrade buffs and blessing re-applied | `stat`, `bf` |

Probe mutations: a shop price read by a buy, a dialog's run removed refusing an `n_run`, a recipe's material, an
upgrade rate read by a forced attempt, a shell upgrade bonus read by a sheet, a perfection effect read by a
transformed sheet, a shop sign re-sent.

## Persistence

- **Migration 0006** (contract): `gold_events` (D140).
- **`items.lines` version 3** (D145); `characters.extra` unchanged.
- **Durable saves** (D141) are ordinary saves sent at once and waited for; `SaveDone` gains *stored* vs *superseded*
  (contract, shard inbox; the runtime's worker already knows which).
- Not saved: open windows, held answers (a held answer's state is in the snapshot), forced outcomes.

## GM commands

| Command (`$` alias) | Parameters | Does | System |
|---|---|---|---|
| `player.gold` (`gold`) | `<amount>` \| `+<n>` \| `-<n>` | sets the gold through D140 (logged) | rewards |
| `player.reputation` (`rep`), `player.dignity` | `<value>` | sets them (shop tests) | shops |
| `upgrade.force` | `<outcome> [count]`, development only | the next attempts' outcomes (D143) | upgrades |
| `audit.check` (`audit`) | `[character]` | D142 | the host (`crates/runtime`: a persistence query, like the content dry run's counts) |
| `npc.inspect` | `<npc>` | its placement, dialog and runs, shop, recipes | npcs |

`$item`, `$shell`, `$runes`, `$cellon`, `$tattoo` stay (they now log as commands did).

## Agent toolkit

- **Scenarios** (both modes, golden transcripts): `scenarios/npcs/` (talk in and out of reach; each window opened by
  its button; a run the dialog lacks refused; `u_i` of a potion, a card and a costume), `scenarios/shops/` (list,
  buy, buy stacked, tax by dignity, reputation item, sell, sell past the gold limit, a reload between listing and
  buy, skill shop buy and its refusals, unlearn, crafting at an NPC and with a producer item),
  `scenarios/upgrades/` (each system with every outcome forced, every refusal, the protected variants; one unforced
  seeded run per system; a durable attempt whose save fails, then succeeds, then the released answer; a logout with
  a held answer and the stored state at the next login; `audit.check` clean after every scenario). The scenario API
  gains `p:talk(npc)`, `p:run(npc, kind, arg)`, `p:shop(npc, tab)`, `p:buy(...)`, `p:sell(...)`, `p:craft(...)`,
  `p:use_item(...)`, `p:upgrade(type, ...)`, `world.fail_saves(n)` (simulator: the memory store refuses the next `n`
  saves).
- **The recorder:** format 13: open windows, held answers with their versions, forced outcomes, gold events waiting.
- **The probe:** the mutations above.
- **The swarm:** `--economy` makes each bot buy, sell and upgrade in a loop at an NPC (nightly soak with
  `audit.check` on every bot at the end: plan §13.2 conservation).

### Budgets

Gates at first measurement × 1.5, regression alarms only (D33):

| Budget | Ceiling | Measured by | Runs |
|---|---|---|---|
| `player_entity_bytes` | 640 (today's) | with the interaction option (8 bytes: 632) | every pull request |
| `npc_request_allocations`, `buy_allocations` (warm) | 0 beyond the listing's output | counting allocator | every pull request |
| `upgrade_attempt_allocations` (warm, forced success) | the held answer and the snapshot only | counting allocator | every pull request |
| `durable_answer_ms` p99 (attempt to released answer) | 50 ms | the swarm with `--economy` against PostgreSQL | nightly |
| `busy_map_tick_p99_ns` with the economy swarm | 2 ms (plan §11) | the swarm | nightly |

## Tasks

Two batches (D152), one pull request each. Tasks branch from their batch branch; the brain merges them into it; each
batch gets one council (all three reviewers at high) and one pull request into `dev`. Every task writes its spec part
and lists its contract changes in their own commits. Effort is the owner's per-token choice (2026-12-06): medium by
default, high only for the hard core.

### Batch A: NPCs, shops and the economy core (`feature/npcs`)

Talking to NPCs, their windows, shops, crafting, item use, and the machinery batch B's upgrades stand on. The content
change (every new kind and table, batch B's too) lands on the content repository's `dev` with it.

#### 7.1 Content: dialogs, shops, recipes and the upgrade tables (contract: content format 5)

- **Delivers:** the kinds `Dialogs`, `Shops`, `Recipes`, `UpgradeRules` with documents, validation, parts, diff
  entries and view accessors; the new tables in `shells.toml`, `runes.toml`, `cellons.toml`, `tattoos.toml`,
  `specialists.toml`, `world.toml` `[economy]`; format 5; synthetic content; `importer game-data` reading
  `npctalk.dat`; `importer reference-data` converting shops, recipes and every upgrade table once, with the report;
  `importer check`; the content repository's change. Spec: `docs/spec/content/{format,import,reload}.md`.
- **Owns:** `crates/content-kinds` (the new kinds and tables), `tools/importer`, `synthetic-content/`, the content
  repository's change, those specs.
- **Depends on:** nothing.
- **Branch:** `feature/npcs-data`.
- **Effort:** medium: kinds and converters of 5.1's and 6.1's shape; many tables, no new machinery.

#### 7.2 Economy core: gold log, durable answers, audits (contract: migration 0006, shard inbox, `game-api`)

- **Delivers:** `Progress::change_gold` and every existing gold change moved onto it (pickup, rewards, commands);
  `gold_events` (migration 0006, the Postgres and memory stores, the shared suite, waiting events in snapshots);
  `max_gold`; `Ctx::durable` and `Ctx::hold`, the interaction box on `Player` (held part), the immediate save, the
  release on a stored version, `SaveDone`'s stored vs superseded (runtime worker and shard), the failure line and the
  retry, exit and takeover behaviour; `audit.check` (persistence query, MCP and `$audit`); `upgrade.force` plumbing
  (a per-player forced queue the upgrades system reads); `player.gold`; recorder format 13 (held answers, forced
  outcomes, gold events); `world.fail_saves` in the simulator; a test system's durable action for the scenarios
  until 7.5 lands; `scenarios/economy/` (hold, fail, retry, release, logout, takeover; audit); the
  `durable_answer_ms` budget's harness. Spec: `docs/spec/economy/{durability,audit}.md`, `world/saves.md`,
  `characters/data.md`, `items/instances.md` (events), `toolkit/{recorder,commands,budgets}.md`.
- **Owns:** `crates/world/src/progress.rs` (gold), `crates/world/src/player.rs` (the interaction box),
  `crates/game-api/src/ctx.rs` (durable, hold), `crates/shard` (immediate save, release, recorder),
  `crates/runtime` (the worker's answer, `audit.check`), `crates/persistence` (migration 0006, audit query),
  `player.gold` in `crates/systems/rewards`, those specs.
- **Depends on:** 7.1's `[economy]` table (its first commit).
- **Branch:** `feature/npcs-economy`.
- **Effort:** high: the save path and its answer, where a subtle bug shows an outcome that is then lost or loses
  gold.

#### 7.3 NPC dialogs, windows and item use (contract: `game-api` registries)

- **Delivers:** `systems/npcs` (new): `npc_req` with reach, `NpcTalked`, `n_run` owned here with
  `Registrar::npc_run` (companions' kind 4 moved onto it), the dialog check from `Dialogs`, the window part of the
  interaction box, `wopen` for kinds 2, 10, 12, the crafting kind's window for 7.4; `Registrar::guri` (presence's
  emotes moved onto it) and `Registrar::item_use`; `u_i` in the inventory system with wearing from the card and
  costume pockets, recovery potions and specialist point items; `npc.inspect`; the shop sign with the NPC's `in`
  (presence) from `Shops`; `scenarios/npcs/`; `npc_request_allocations`. Spec: `docs/spec/npcs/{dialogs,windows}.md`,
  `items/use.md`, `items/equipment.md` (question 1), `world/{visibility,packets,emotes,movement}.md`,
  `monsters/entities.md`.
- **Owns:** `crates/systems/npcs`, `crates/game-api/src/registry.rs` (the three registries), `crates/packets/src/
  npcs/`, `u_i` in `crates/systems/inventory`, the moved registrations in `systems/{companions,presence}`, those specs.
- **Depends on:** 7.1 (`Dialogs`, `Shops`: first commit), 7.2's interaction box (first commit).
- **Branch:** `feature/npcs-dialogs`.
- **Effort:** medium: routing and checks over existing entities; the registries are small and mirror `packet`.

#### 7.4 Shops and crafting

- **Delivers:** `systems/shops` (new): `shopping`, `n_inv` (items, skills), `buy` (items, skills with class points),
  `sell` (items, skills), tax, reputation prices, limits, the listing's version, `smemo`; crafting (`m_list`,
  `pdtse`) at NPCs and with producer items; the rarity bonus roll moved from `systems/inventory/src/rarity.rs` to
  `rules::items` (shared with 7.5); `player.reputation`, `player.dignity`; item and gold events with their sources;
  `scenarios/shops/`; `buy_allocations`. Spec: `docs/spec/shops/{shops,crafting}.md`, `items/inventory.md`.
- **Owns:** `crates/systems/shops`, `crates/packets/src/shops/`, `crates/rules/src/items/`, those specs.
- **Depends on:** 7.3's first commit (windows, registries), 7.2's gold path.
- **Branch:** `feature/npcs-shops`.
- **Effort:** medium: rules over content with known packets; gold and item changes go through 7.2's paths.

### Batch B: upgrades (`feature/upgrades`)

Every upgrade, then the owner's play test of the phase.

#### 7.5 The upgrades system, equipment, rarity, sum, conversion, perfume, cellons (contract: `ItemLines` v3)

- **Delivers:** `systems/upgrades` (new): `up_gr` with the type table and its window or item gates, the attempt shape
  (check, spend, roll, apply, held answer), the forced outcomes; `Lines` and `ItemLines` version 3 (every new value
  of D145, landed in the first commit for 7.6 and 7.7), `e_info`/`eqinfo` with them; equipment upgrade (normal and
  heroic tables, scrolls, amulet charges, fixed), rarity (amulets, scrolls, the confirmation), sum, partner
  conversion, perfume, cellons and the cellon eraser; `scenarios/upgrades/` for its part; `upgrade_attempt_
  allocations`. Spec: `docs/spec/upgrades/{equipment,rarity,jewels}.md`, `items/{instances,packets}.md`.
- **Owns:** `crates/systems/upgrades` (routing, attempt, equipment, rarity, sum, cellons), `crates/world/src/items/
  instance.rs` (lines), `crates/persistence` (`ItemLines` v3), `crates/packets/src/upgrades/`, those specs.
- **Depends on:** batch A merged into `dev` (or `feature/npcs` while it is reviewed).
- **Branch:** `feature/upgrades-equipment`.
- **Effort:** high: the first destroying attempts on the durable path, and a persistence version.

#### 7.6 Shells, runes and tattoos

- **Delivers:** shell identification (`guri 204`), applying (`qna`), the eraser, the shell upgrade (modes, `req_info
  14`, `su_suc`, solvent, purifier, protection) and the sheet's `value + weight × bonus`; rune carving (four types,
  removal, anvil, hammer, solvent, the bounded draw); tattoos (learn, upgrade, protected, remove, `tchange`); the
  items' `u_i` and `guri` kinds; `scenarios/upgrades/` for its part. Spec: `docs/spec/upgrades/{shells,runes,
  tattoos}.md`, `stats/sheet.md` (shell weights).
- **Owns:** those modules of `crates/systems/upgrades`, the shell weight in `crates/rules/src/stats/sources/item.rs`,
  those specs.
- **Depends on:** 7.5's first commit (routing, attempt shape, lines v3).
- **Branch:** `feature/upgrades-carving`.
- **Effort:** medium: 7.5's attempt shape repeated over Phase 4's draw rules; durability is 7.2's.

#### 7.7 Specialist upgrade, perfection and wings

- **Delivers:** card upgrade +1 to +20 (scrolls, free scrolls, sigil, destroyed cards refused everywhere: wearing,
  transforming, upgrading), perfection with stones, the perfection values on the sheet (D110's source), the point
  caps above +15 and the rows above level 100, the +18 to +20 buffs and the +20 blessing with the gem items, wings
  items and looks, `slinfo` with every new field; the specialists system's reconcilers for the buffs; `scenarios/
  upgrades/` for its part. Spec: `docs/spec/upgrades/specialists.md`, `specialists/{cards,points,transformation}.md`,
  `stats/sheet.md`.
- **Owns:** the card modules of `crates/systems/upgrades`, `crates/rules/src/stats/sources/specialist.rs`
  (perfection, caps), the buffs in `crates/systems/specialists`, those specs.
- **Depends on:** 7.5's first commit.
- **Branch:** `feature/upgrades-specialists`.
- **Effort:** high: destroys the most valuable items and changes the transformed sheet every fight reads.

## Order and parallelism

At most two compiling agents at once (the two build slots).

| Step | Tasks |
|---|---|
| A | 7.1 content ∥ 7.2 economy core (from 7.1's first commit, once `[economy]` compiles) |
| B | 7.2 continued ∥ 7.3 dialogs, windows, item use (from 7.1's and 7.2's first commits) |
| C | 7.4 shops and crafting (from 7.3's first commit) ∥ 7.3 or 7.2 finishing |
| D | batch A: `xtask verify`, council, pull request, Greptile, merge into `dev`; the owner talks, buys, sells and crafts in the real client ∥ `feature/upgrades` cut from `dev` after it (or from `feature/npcs` while it is reviewed); 7.5 |
| E | 7.6 ∥ 7.7 (both from 7.5's first commit) |
| F | batch B: verify, council, pull request, Greptile, merge; the owner's play test; the Phase 7 dossier |

If batch A's review is late, 7.5 branches from `feature/npcs` and `feature/upgrades` merges `dev` once batch A lands,
so its pull request shows only batch B.

**What each council covers.** Batch A: the conversions against the reference data (shops with prices, recipes,
upgrade tables: counts and refused rows) and `npctalk.dat`; validation and reload of the new kinds; the dialog check
(no request the NPC's dialog lacks, reach on every request); the registries and the moved `n_run` and `guri`
handlers; `u_i`; shop prices, tax, limits, the listing version, selling only at an open shop, equipment charged
once; skill shop checks; crafting; **the gold path (every caller moved, no gold change outside it) and the gold log;
the durable hold (released only on a stored version, never on superseded; failure, retry, exit, takeover; no held
bytes to another session); the audit**; migration 0006; recorder 13; budgets. Batch B: the type table and its gates;
every handler's check-before-spend order; every rate table against the reference data and the reference defects not
copied (heroic table read, rarity caps, cellon chance, identification of shells only, perfection cap, free scrolls,
bounded rune draw); each outcome's item events and gold events; lines v3 and its version read; the shell weight on
the sheet; destroyed cards everywhere; perfection, caps and buffs on the transformed sheet and their reconcilers;
budgets. Each batch's scenarios: A `scenarios/{npcs,shops,economy}/`; B `scenarios/upgrades/`, both modes.

## Done when

- `cargo xtask verify` passes on both batch branches with rungs 1–4, and CI is green on Blacksmith.
- The full content's new kinds import and pass `importer check`; the probe passes for every new part, also after a
  rollback.
- `scenarios/{npcs,shops,economy,upgrades}/` pass twice in the simulator with equal transcripts and once live; every
  earlier scenario still passes (transcripts change only where the shop sign and the moved registrations send or
  take packets); `audit.check` is clean after each.
- The budgets have numbers; a warm buy and a warm NPC request allocate nothing; the nightly economy soak ends with a
  clean audit on every bot.
- The owner, in the real client on the live rung: talks to NPCs and opens each window their dialogs offer, is refused
  out of reach; buys equipment, stacks and a reputation item, sees the tax, sells, learns a skill at the skill shop,
  crafts at an NPC and with a producer item; uses potions and wears a card from its pocket; upgrades equipment to +10
  with and without scrolls and sees each outcome, gambles rarity with amulets, sums gloves, adds cellons; identifies,
  applies and upgrades a shell, carves runes, learns and upgrades a tattoo; upgrades a card to +20, perfects it, puts
  on wings, transforms and sees the buffs and the sheet in `$stats`; stops the database during an upgrade and sees
  the result only once it is stored; runs `$audit` on the character.

## Earlier open points settled or moved

| Point | Here |
|---|---|
| D130: specialist upgrading, perfection, stones, the +16 to +20 effects | D138, D139 (7.7) |
| D130: card costumes | out: no source implements them (D151) |
| `items/instances.md` question 2: upgrade maxima of other kinds | the content's tables per system (D146–D149); equipment +11 to +13 owner question 1 |
| `items/equipment.md` question 1: wearing from the card and costume pockets | D134 (7.3) |
| `specialists/cards.md`: stones, perfection, wings look 0 in `slinfo` | D145, D139 (7.7) |
| `specialists/points.md`, `content/format.md`: levels above 100, rows above level 100 | D139 (7.7) |
| `content/import.md`: +18 to +20 buffs, +20 blessing; NPC `item_shop` and `skill_shop` not converted | 7.1, 7.7; `quest_dialog_id` stays Phase 9, `custom_name` and `can_attack` later |
| `world/visibility.md`: an NPC's shop sign | D135 (7.3) |
| `world/movement.md`, `world/emotes.md`: an open shop as a hold | the window is checked at use; nothing holds movement (D133) |
| D109: potions and food that give specialist points | potions 7.3; food later (D151) |
| Plan §9: economic events durable before the client sees success | D141 (7.2) |

## Changes to `docs/plan.md`

Made with this plan: §14 item 7 made concrete (the systems in and out, the two batches); §9 the durable answer (a
whole snapshot sent at once, the answer held until a stored version), the gold log and the audit; §7.3 dialogs as
client data imported every time, shops and recipes as reference data; §5 the new system crates; §8.2 perfection and
the shell upgrade as parts of their sources; §10.2 forced outcomes and the audit command.

## Decisions

| # | Question | Answer |
|---|---|---|
| D131 | What an NPC offers | Its dialog in the client's `npctalk.dat`, imported every time into `dialogs.toml`; a request is allowed only when the NPC's dialog has the button that sends it. Phase 9 extends the dialog choice in one place; `NpcTalked` for talk objectives. *Brain proposal; client data.* |
| D132 | Reach | 5 cells on every request naming an NPC, checked at use (content `npc_reach`). Not the reference's none. *Brain proposal.* |
| D133 | Windows | One open window per player in a boxed `Interaction` (with the held answer), set by the request that opens it; the reference's window codes for run kinds 2, 10, 12 (only buttons the dialog has), 14; nothing holds movement. *Brain proposal.* |
| D134 | Item use and shared headers | `u_i` in the inventory system, dispatched by the item's `use` effect; `Registrar::{npc_run, guri, item_use}` (contract) so `n_run`, `guri` and item effects are shared by systems; companions and presence move onto them. *Brain proposal.* |
| D135 | Shops | `shops/<map>.toml` keyed by placement, converted once; the sign with the NPC's `in`; listing with tax; buying with the listing's content version checked, equipment charged once, reputation items; selling only at an open shop in reach; no buy-back. *Brain proposal; reference data and behaviour minus its defects.* |
| D136 | Prices and limits | Row price or item price × amount × the dignity tax (shown and charged alike); sale `max(1, price / 20)` (sell kind: full); gold at most 1,000,000,000; stack size per buy. *Brain proposal; reference values, `Assumed`.* |
| D137 | Crafting | `recipes.toml` (producer: placement, NPC vnum or item); `n_run 14` and producer items; `pdtse` preview and craft; always succeeds; write-behind. *Brain proposal; reference.* |
| D138 | Specialist upgrade | +1 to +20 by the reference tables, scrolls by range (dragon scroll above +15: official client), free scrolls and sigil; destroy keeps the card as `specialist.destroyed`; souls kept when protected. *Brain proposal.* |
| D139 | Above +15, perfection, wings | Point caps 105–120, the rows above level 100, buffs at +18 to +20 while transformed, the +20 blessing by gem element; perfection by range and weights, no value past 50, on the sheet; wings design and looks from content. *Brain proposal; reference data.* |
| D140 | Gold | One path (`change_gold`) with a gold event per change, `gold_events` (migration 0006) keyed and written like item events; the gold limit applied there. *Brain proposal (plan §9).* |
| D141 | Durable before success | Every upgrade attempt: applied in the world, answer held, a save sent at once, the answer released only on a **stored** version at or above it (`SaveDone` tells stored from superseded: contract); on failure a delay line, busy for economy actions, retried every 10 s; logout or takeover show the stored state. No separate transaction path: the whole versioned snapshot is the transaction. *Brain proposal (plan §9 made concrete).* |
| D142 | Audit | `audit.check`: the gold balance chain and item creation and destruction against the stored rows; details carry rolls and values before and after; nightly on every soak bot. *Brain proposal.* |
| D143 | Rolls | The shard's generator in a written order per attempt; rates in parts of 10,000; `upgrade.force` (development only) for scenarios. *Brain proposal (AGENTS.md §1.6).* |
| D144 | The upgrades system | `systems/upgrades` owns `up_gr` with a type table and gates (NPC window in reach or the item held), the shape check, spend, roll, apply, held answer; no partial spending. *Brain proposal.* |
| D145 | New item values | `Lines` version 3: fixed, charges, rune ruin and solvent marks, shell weights and solvent mark, card destroyed, perfection, gem element, wings look; no migration. *Brain proposal.* |
| D146 | Equipment, rarity, sum, conversion, perfume | The reference's rules and tables with the heroic table read, rarity at most 7 (normal) and 8 (heroic), increase never lowering, every sum refusal answered; NPC upgrades to +10. *Brain proposal; reference minus its defects.* |
| D147 | Cellons | The reference's rules with a real chance test and every refusal before spending. *Brain proposal.* |
| D148 | Shells | Identification of shells only, applying with its loss roll, eraser; the shell upgrade as the second reference server builds it (line weights, four modes, solvent, purifier), official by the client's texts; sheet value `value + weight × bonus`. *Owner (shell upgrade from that server, 2026-12-06); brain for the rest.* |
| D149 | Runes and tattoos | The reference's carving (four types, ruin, anvil, hammer, solvent, a bounded draw) and tattoos (learn, upgrade with downgrade, protection, remove, pattern change). *Brain proposal.* |
| D150 | Content and reload | Kinds `Dialogs` (client, every import), `Shops`, `Recipes`, `UpgradeRules` (reference, once), new tables in the upgrade files, `specialists.toml` and `world.toml`; format 5; the table "Reload". *Brain proposal.* |
| D151 | Out of Phase 7 | Fairy upgrade, enchantment and creation (the owner's; the type table is the seam); the pet trainer; partner card fusion (owner question 3); costume fusion and card costumes; boxes, relics, cella refiners, food and snacks; bank, warehouse, teleport, respawn, class change and every other `n_run`; quest dialogs (Phase 9); the reference's custom fast upgrades, pity and event bonuses. *Owner (fairies, pet trainer); brain for the rest.* |
| D152 | How Phase 7 is cut | Two batches: A NPCs, shops and the economy core (content for both, gold log and durable answers, dialogs and item use, shops and crafting); B upgrades (equipment and jewels, shells, runes and tattoos, specialist cards). New crates `systems/{npcs,shops,upgrades}` (contract: crate graph). *Brain proposal.* |

## Questions only the owner can answer

Each is answered by the recommendation while the owner sleeps; the task that needs it follows it.

1. **Equipment +11 to +13.** The official game has them (Phase 4 allows them for `$item`), but no source gives their
   materials and rates. *Recommendation:* NPC upgrades stop at +10 as the reference data does; +11 to +13 stay
   `$item`-only until you give the official table, which is then content rows with no code change.
2. **The shell upgrade's numbers.** *Settled (brain, 2026-12-06):* the second reference server's content with its
   `shell_upgrade_configuration.yaml` is on the owner's machine; task 7.1 converts it once (D69's rule).
3. **Partner card fusion** (`up_gr 93`). The reference builds it, but its eight stats have no place in Phase 6's
   partner card model, and its code crashes in four ways. *Recommendation:* out of Phase 7, kept for when the
   official behaviour is known.
4. **Reputation-priced shop items.** The reference rolls their rarity (100, 100, 70, 50, 30, 15, 5, 1) and binds them
   to the buyer. *Recommendation:* follow the reference, `Assumed`, and correct it in your play test if the official
   shop differs.
