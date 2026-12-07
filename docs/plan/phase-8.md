# Phase 8: social and economy

Detailed plan for item 8 of the roadmap ([plan](../plan.md) §14). Status: **planned**. The owner reviews the finished
phase (spec and code together) in the `dev → main` review (D13). Decisions D153–D170 are at the end; the ones marked
*brain* are proposals for that review. When the owner is away, each owner question takes the brain's recommendation
until the owner says otherwise.

## Goal

At the end of Phase 8 the server is a live social world with a durable player-to-player economy across channels:

- a deterministic **realm coordinator** (`crates/realm`) owns every piece of realm-wide state (online directory,
  cross-channel whispers and broadcasts, friends and blacklist, families, mail, bazaar), running on its own thread in
  the live runtime and deterministically inside the simulator;
- **chat** behaves as the official servers do: map `say` (with linked-map colours), cross-channel whispers (`/Name`),
  group chat (`;`), cross-channel family chat (`:`), cross-channel friend chat (`btk`/`talk`), speakers and item
  speakers, hero chat, cross-channel GM shouts and Phase 7's +10/+21 upgrade shouts, and persisted mutes enforced on
  every player-authored channel;
- **character social options** (`gop 1..17`) have one owner, sync in `stat`, persist across logins, and are enforced on
  every social interaction;
- **groups** (parties of up to 3) form, promote leaders in join order, sync member bars (`pst`) and map tags (`pidx`),
  and share loot (`ByOrder` over same-instance members, `Everyone`) and experience through the official formula;
- **friends and blacklist** persist atomically, push live cross-channel online status (`finfo`), and gate social
  interactions cleanly;
- **families** can be founded by a party of 3 at Mimi Mentor, managed through `%` commands and the family window
  (`fauth`, `fmg`, notice, quote of the day, `ghis` history), earn FXP and levels 1–20, buy official upgrades at
  Salim's shop (attack/defence on the stat sheet and companions, potion bonus, member and warehouse caps), carry a
  faction, and share an **atomic family warehouse**;
- **mail** supports player-to-player text notes (`pst`/`post`) with cross-channel delivery and properly persisted
  two-sided deletion, plus system item parcels (`pcl`/`parcel`) claimed atomically;
- **trade** (`req_exc`/`exc_list`/`exc_close`) exchanges items and gold between two players on the same map in **one
  atomic database transaction** for both characters;
- **bazaar** (NosBazaar) lists, searches, modifies, buys and claims items across channels with NosMerchant Medals,
  official limits and fees, an in-memory search index, and atomic character-plus-listing escrow transactions;
- **item lineage and audits** survive every transfer (`sent`/`received` item events and a realm-wide audit pairing
  every transfer and escrow row), and every economic action holds its client answer until stored (D141).

Out of scope (D169): player personal shops (`m_shop`, owner question 1); family missions and achievements beyond the
empty `fmi` and counter seam (Phase 10–11 activities); family ranking (`frank_cts`); wedding/marriage flow beyond the
`Spouse` relation seam; bank and bank gold in trade; return-point sharing (`pjoin 5..7`) beyond the seam; Act 4 faction
chat and eggs beyond storing and applying the family faction; custom reference-server systems (offline friend chat
storage, free achievement family upgrades, Act 4 boss resistance upgrades, disabled group EXP penalty).

## Sources

- The code as it is (`dev` `9ef19a48`):
  - `crates/packets/src/chat.rs` (`Say`, `Speech`, `ChatColor`, `ScreenMessage`, `CommandLine`, `Guri`; no `say`
    handler registered; `EntityRef` cannot encode speaker-less `say 1 -1`, `packets.md` Q9);
  - `crates/systems/presence` (emotes via `guri`, `in` and `c_info` already carrying empty family fields);
  - `crates/systems/companions/src/lib.rs:86` (currently owns `gop` for options 6 and 7 only);
  - `crates/systems/rewards/src/drops.rs:76` (`drops::owner` D104 seam for groups) and `reward_experience`;
  - `crates/systems/inventory/src/lib.rs:74` (owns `eqinfo`);
  - `crates/systems/shops` (family shop menu 5 / sign 48 exists and lists nothing today);
  - `crates/systems/upgrades/src/attempt.rs:459` (+10/+21 shout on `Audience::ShardExcept`, Phase 7 Q5);
  - `crates/rules/src/combat/stages/type_a.rs:14` (`dmg.total.family` bucket already present);
  - `crates/world/src/player.rs` (640 of 640 bytes — **0 bytes spare**), `interaction.rs` (boxed `Interaction`),
    `progress.rs` (boxed `Ledger`, `change_gold`), `items/events.rs`, `output.rs` (`Audience`);
  - `crates/shard/src/` (`message.rs`, `sequence.rs` single-character `save_with`, `record/format.rs` format 13);
  - `crates/runtime/src/` (`hub.rs` `Hub.presences` for takeovers, `host.rs`, `saves.rs` `SaveWorker`);
  - `crates/persistence/src/` (migrations `0001`–`0006`; `items::replace` refusing cross-character IDs; `gold.rs`
    per-character `audit`; `characters.extra` version 4; `CharacterOptions` with 5 flags);
  - `crates/testkit/src/sim/` (`Simulator::step`, `SimStore`) and `crates/scenario/` (single/multi-client runner);
  - `tools/importer` (`Item.dat` drops family-upgrade DATA fields and medal effect/duration lines today);
  - `crates/content-kinds` (format 5, 23 kinds).
- The specs this phase extends or settles: `docs/spec/world/{packets,visibility,saves,entry,movement}.md`,
  `docs/spec/economy/{durability,audit}.md`, `docs/spec/items/{instances,packets,use}.md`, `docs/spec/shops/shops.md`,
  `docs/spec/rewards/{drops,experience}.md`, `docs/spec/stats/sheet.md`, `docs/spec/combat/damage.md`,
  `docs/spec/upgrades/equipment.md` (§10 Q1: cross-channel shouts), `docs/spec/content/{format,import,reload}.md`,
  `docs/spec/toolkit/{recorder,commands,budgets,scenarios}.md`.
- **Reference behaviour** (`AGENTS.md` §1.1; never named here):
  - **Chat:** taken from the two official-behaviour references only (not the first reference, whose chat is custom):
    session glued-prefix routing (`/`, `;`, `:`, `!`, `%`), `say`, `spk`, `sayitemt`, `hero`, `btk`/`talk`, speaker
    `u_i` → `guri 10 3` → `guri 4`, GM shout, `gop`/`stat` option bits, mute.
  - **Groups, friends, families, mail, trade, bazaar:** cross-checked across all three references, with the official
    client's binary analysis, `npctalk.dat`, `Item.dat` and English client texts winning wherever a reference differs.
- **Reference defects not to copy** (documented in each system's spec so no reviewer "fixes" ours back):
  - *Chat:* whisper echoes to sender before checking `WhisperBlocked`/blacklist; empty whisper accepted; group chat has
    no length cut; mute ignored on whisper, group, family, friend and hero chat; item speaker `Remove(0,4)` breaks at
    slot ≥ 10 and throws without `{}`; one reference consumes the speaker item before validating; bus double-delivery
    risk on family chat and GM shout; hard-coded NosVille↔Cylloan map IDs and colours.
  - *Groups:* invitations never expire and survive target logout; decline ignored if already in a group; leader
    succession `ElementAt(1)` assumes leader at index 0; `ByOrder` round-robin assigns drops to off-map members; state
    changes deferred to a 1 s tick; two references disabled official group EXP sharing.
  - *Friends:* non-atomic two-row friend writes; stale denormalised `RelatedName`; login omits `finit`/`blinit` when
    empty; no blacklist size limit; blacklisting requires target online on the same channel.
  - *Families:* warehouse dupes/loses items across two write-behind processes (so two references disabled it); no
    unique constraint on membership (races allow two families or exceeding capacity); rejoin cooldown never enforced;
    creation and upgrade gold taken *after* async RPC; disband orphans warehouse items; rank checks run on stale
    channel cache; history trim loop skips every other entry; stray `)` in `gmbr` join date; `%Gender` broadcast to
    whole channel; upgrades handed out free by achievements instead of bought from Salim.
  - *Mail:* parcel claim deletes row before write-behind inventory save (crash loses item); parcel creation queued
    async; one reference drops note delete flags on restart; note lock ordering can deadlock on simultaneous A↔B;
    `pst 1` throws on missing body; 50-note limit counts sender only.
  - *Trade:* listing the same `(pocket, slot)` twice in `exc_list` duplicates items; broken `CanReceive` space check
    and silent overflow to mail; non-atomic transfer re-creating items with new IDs; gross instead of net gold check;
    `eqinfo 5` off-by-one; missing space between equipment entries in one reference's `exc_list`.
  - *Bazaar:* non-atomic register and buy across RPC + write-behind (dupe/loss on crash); broken sale-fee formula
    (`SaleFee * sold / amount` under-charges by amount); full inventory overflows to mail; gold over limit sent to bank
    instead of refused; specialist cards blocked despite the client's Specialist category; per-vnum sort instead of
    global sort; page size read from wrong setting; missing NPC distance check; `c_mod` confirmation/fee skipped in one
    reference.

Each task writes its spec alongside the code, with the source of every rule: `docs/spec/realm/coordinator.md`,
`docs/spec/chat/chat.md`, `docs/spec/social/{options,groups,friends}.md`, `docs/spec/families/{families,warehouse}.md`,
`docs/spec/mail/{notes,parcels}.md`, `docs/spec/trade/exchange.md`, `docs/spec/bazaar/bazaar.md`, plus updates to
`docs/spec/economy/{durability,audit}.md` and `docs/spec/world/saves.md`.

## Architecture: Realm, Durability and Budgets

### Deterministic realm coordinator (D153, D154)

Plan §3 places state that spans channels by nature under one realm-scope owner reached by messages.

- **`crates/realm`** (new deterministic game crate: no wall clock, no global RNG, no I/O, fixed-order collections):
  `Realm::handle(&mut self, msg: RealmInbound, now: Tick) -> Vec<RealmOutbound>`.
  - Owns:
    1. **Online directory**: `CharacterId -> OnlineEntry` (name, shard, channel, map, level, hero level, class, gender,
       family id, routing-relevant option bits, muted-until) + case-folded name index (`BTreeMap<Box<str>, CharacterId>`).
       Kept separate from `Hub.presences` (which stays the host's takeover lock).
    2. **Cross-channel routing & broadcasts**: whispers, speaker/hero/GM shouts, Phase 7's +10/+21 upgrade shouts
       (`RealmAudience::{All, AllExcept, Channel, Character, Family, Friends}`), resolved to per-shard deliveries so
       each shard encodes in its receivers' codepages.
    3. **Friends & blacklist**: lazily loaded per character at entry, cached while online, written atomically.
    4. **Families**: loaded at startup, serialized rank/member/upgrade/warehouse decisions.
    5. **Mail**: notes and parcels, instant cross-channel delivery when online.
    6. **Bazaar**: active listings loaded at startup, in-memory search index, in-flight reservations.
- **Shard ↔ Realm contract** (`game-api`, `shard`):
  - Systems emit `Ctx::realm(RealmRequest)` → `Outbound::Realm { from_shard, request }`.
  - The shard engine automatically emits presence updates on enter, exit, map change, level/hero-level change, option
    change and mute change.
  - Realm answers arrive as `Inbound::Realm(RealmAnswer)` and dispatch via `Registrar::realm_answer(kind, handler)`
    (mirroring `npc_run` and `guri`).
- **Hosting:**
  - **Runtime (`crates/runtime`):** runs `Realm` on a dedicated OS thread (`realm-0`) with a bounded inbox
    (`inbox_limit`, refusal answers requester "busy"; `WriteDone` answers are never refused), panic containment per
    request (logs `FaultReport`, releases any reservation held by the faulted request), and a small realm write-behind
    worker for non-economic realm state (relations, notes, family metadata/logs).
  - **Simulator (`crates/testkit`):** stepped deterministically after each shard round in `Simulator::step` (draining
    `Outbound::Realm` in ascending shard index and emission order, feeding `Realm`, routing `RealmOutbound` into shard
    inboxes). Multi-channel scenarios are 100% deterministic with byte-stable golden transcripts.
  - **Recorder (format 14):** records the realm's inbox alongside shard recordings and adds `SaveJoint`, `SaveWith`,
    `Realm` and trade state.
- **Phase 7 Q5 settled:** `+10` equipment, `+21` rune, `+9` tattoo and `+15..+20` specialist upgrade shouts keep the
  upgrading player's own copy held until stored (`ctx.hold(player)`), and send the copy for everyone else through
  `ctx.realm(Broadcast { audience: AllExcept(player), ... })` so every channel sees it.

### Transfer lineage, audit and multi-entity durability (D155, D156)

Plan §9 requires trade, bazaar, mail and warehouse to be durable before the client sees success, with no duplication
or loss on crash.

1. **Item lineage (`sent` / `received`, migration 0007):**
   - `ItemEventKind` gains `Sent` and `Received` (`item_events.kind` CHECK updated).
   - Transfers **preserve item IDs**. Partial stack transfers split first (creating a new ID on the giver), then send
     the whole split stack, so `sent` and `received` always move a whole item with its ID.
   - `sent` detail: `{"to": <char_id | "bazaar" | "mail" | "family">, "ref": <id>}`; `received` detail:
     `{"from": ..., "ref": <id>, "rarity": r, "upgrade": u}` (providing values for the `values` check).
   - Per-character `audit.check` upgrades its item trail to an **ordered state machine** (`created`/`received` → held;
     `destroyed`/`sent` → not held; end state held ⇔ stored).
   - New **`audit.realm`** (MCP & `$audit.realm`) verifies cross-character conservation: every `sent` pairs with either
     a matching `received` (same item ID and ref) or an active escrow row (`bazaar_listings`, `mail_parcels`,
     `family_warehouse_items`); no item is both stored in `items` and in escrow; every `bazaar_listings.gold_held`
     equals `price * sold` (minus claimed).
   - Escrowed items live in their owner's table with their full values, lines and original `item_id` (`items` keeps
     `character_id NOT NULL`).
2. **Joint two-character save (Trade on one shard):**
   - `Outbound::SaveJoint { saves: [JointPart; 2], id }`.
   - `CharacterRepository::save_characters(&[Part; 2])` runs **one PostgreSQL transaction**: locks both character rows
     in ascending `CharacterId` order (`FOR UPDATE`, deadlock-free), checks both versions, executes **all item deletes
     before any item upserts** (allowing the same `item_id` to move from A to B), writes both `item_events` and
     `gold_events`, and commits.
   - `SaveWorker` occupies both characters' in-flight slots for a joint job; later saves wait behind it and never
     supersede it. While a joint save is unconfirmed, any retry or final save of either character is sent as a joint of
     both. Both clients hold their answers (`Ctx::hold`) until `Saved::Stored` arrives for both.
3. **Character + Realm atomic save (Bazaar, Mail parcels, Family creation/upgrades/warehouse):**
   - `Outbound::SaveWith { save, realm: RealmWrite }`.
   - **Authority rule:** the Realm decides and *reserves* the operation in memory (serializing concurrent buyers,
     claims, warehouse moves and family writes); the character's shard applies the character side, holds the client
     answer (`Ctx::hold`), and emits `SaveWith`.
   - `CharacterRepository::save_character_with(snapshot, version, realm_write)` applies the character snapshot AND the
     realm row change (with optimistic version check) in **one PostgreSQL transaction**.
   - The host delivers `SaveDone` to the shard (releasing the held answer) AND `RealmInbound::WriteDone` to the Realm
     (finalizing or releasing the reservation).
   - Any cross-channel transfer between two players (bazaar buy/claim, parcel send/claim, family warehouse
     deposit/withdraw) is **two independent escrow transactions** — never a distributed transaction across two shards.

### `Player` memory budget (D157)

`player_entity_bytes` is 640 / 640 today (0 bytes spare). We keep the 640-byte ceiling:

- **Trade state** (`Option<TradeSide>`) goes inside `Interaction` (already `Option<Box<Interaction>>`, `None` when
  idle).
- **Social options bitset** (`u32`), **bazaar medal expiry**, **mute expiry** and **family rejoin cooldown** live in
  `Ledger` (already `Option<Box<Ledger>>` on `Progress`, `None` when default) and persist in `characters.extra` v5.
- **Pending invitations** (group, friend, family, trade), **active groups**, and the **shard-local social cache**
  (blacklist set + family summary for `in`/`gidx`/stat sheet) live in shard-level side tables on `World`, tracked
  under a new `social_bytes` budget.

## Social Options (`gop`) (D158)

- Move `gop` ownership from `systems/companions` to `systems/presence` (which already formats `stat` and owns `c_mode`
  and `guri`).
- `gop <1..17> <0|1>`: keep the exact client checkbox polarity (1–5 arrive as "allow" and store inverted as `*Blocked`;
  6–15 store direct; 16–17 store inverted; 18–19 accepted as no-ops/stored if sent).
- Options update `Ledger` on `world`, emit `Event::OptionChanged` (synced to Realm for whisper/speaker/invite routing)
  and `Event::GroupSharingRequested` (for option 8, handled by `systems/groups`), send `msg 0` confirmation + `stat`
  (and `eq` broadcast for `HideHat` 16).
- `systems/companions` continues reading `auto_revive` from `world` with zero cross-system dependency.
- `stat` option bitmask matches the client; pet/partner auto-revive bit offsets (research O1) are documented as an open
  question to verify in the play test.

## Chat (D159, D160)

Taken strictly from the two official-behaviour chat references (never the custom chat server).

- **Glued prefixes & speaker-less `say` (D159):**
  - The channel dispatcher splits a leading `/`, `;`, `:`, `!` or `%` glued to the first token (e.g. `/Name text` →
    header `/`, body `Name text`; `%Familyinvite Bob` → header `%`, body `Familyinvite Bob`).
  - `Speech` supports speaker-less `say 1 -1 <color> <text>` (settling `packets.md` Q9) and all official `ChatColor`
    codes.
- **Map chat (`say`):** `say 1 <id> 0 <text>` to `MapExcept(sender)`, trimmed and cut to 60 chars, empty or
  GM-invisible dropped, mute checked. Linked maps (e.g. NosVille 1 ↔ Cylloan 228, colours 30/31) configured in
  `world.toml` (not hard-coded). Map chat is not filtered by blacklist (official; owner question 7).
- **Whisper (`/Name text`):** empty body refused; self silently dropped; routed through Realm with case-insensitive
  name lookup. Receiver checks (`WhisperBlocked`, receiver's blacklist; GM exempt) run **before** echoing
  `spk 1 <senderId> 5 <senderName> <text>` to sender (fixing the reference echo-before-check defect). Receiver gets
  `spk 1 <senderId> <5|15> <senderName> <text>[ <Channel: N>]` (channel suffix only cross-channel).
- **Group chat (`;text`):** `spk 1 <id> 3 <name> <text>` to all group members including sender, cut to 60 chars, mute
  checked.
- **Family chat (`:text`):** routed through Realm (no double delivery!). Same-channel members get
  `spk 1 <id> 1 <name> <text>` and `say 1 -1 6 [<name>]:<text>`; other-channel members get
  `say 1 -1 6 <Channel: N>[<name>]:<text>`. Cut to 60 chars, mute checked.
- **Friend chat (`btk <charId> <text>`):** cross-channel via Realm, must be Friend/Spouse, cut to 60 chars, mute
  checked, delivers `talk <senderId> <text>` if online or `msg 0` "not connected" if offline (never stored offline).
- **Speaker (`u_i` on 2173 / 10028 → `guri 10 3 1 <id>` → `guri 4 3` / `guri 4 … 999`):**
  - Validates item ownership (consumes limited 10028 first, **after** validation), mount check, mute, configurable
    cooldown (default 20 s).
  - Plain speaker: `say 1 <receiverId> 13 <Speaker> [<name>]: <text>` (max 120 chars).
  - Item speaker (`data == 999`): safe token parsing (fixing `Remove(0,4)` & missing `{}` crashes), sends
    `sayitemt 1 <senderId> 17 1 <vnum> <name> <text> <itemInfo>`.
  - Audience: realm-wide by default (configurable `speaker_scope = "realm" | "channel"` in `social.toml`, owner
    question 3), skipping receivers with `HeroChatBlocked` or who blacklist the sender.
- **Hero chat (`hero <text>`):** GM or hero reputation icon, cut to 60 chars, mute checked, `msg 5 [<name>]: <text>` to
  receivers without `HeroChatBlocked` (same scope setting as speaker).
- **GM shout (`$shout <text>`):** `msg 2 <text>` + `say 1 <receiverId> 10 (Administrator): <text>` via Realm to all
  channels (no double delivery).
- **Mute:** persisted `muted_until` (game/wall timestamp in `characters.extra` v5), managed by `$mute <player> <mins>`
  and `$unmute <player>`, enforced on **every** player-authored chat channel (`say`, whisper, group, family, friend,
  speaker, hero).

## Groups (D161)

Channel-local in `systems/groups` (matches official NosTale and single-shard map ownership).

- **Packets:** `pjoin <type> <id>` (0/1 invite, 3 accept, 4 decline; 5/6/7 return-point share stubbed as seam),
  `pleave`, `gop 8 <0|1>`, `pinit`, `pst 1`, `pidx`, `dlg` invite prompt.
- **Rules:**
  - Max 3 members; inviter becomes leader; symmetric accept (if either side already leads a non-full group, the other
    joins it).
  - Pending invitations stored in `World`'s side table with timeout (`[social] invite_timeout_ms = 60_000`), cleared on
    disconnect or decline (even if decliner is already in a group, fixing ref defect).
  - Blacklist (both ways) and `GroupRequestBlocked` checked on both invite and accept.
  - Leave on `pleave` or disconnect (NOT on map change). Disbands when 1 member remains. Leader succession picks the
    **first remaining member in join order** (fixing `ElementAt(1)`). Changes apply immediately in the step (no 1 s
    delay).
  - **`pinit`:** 11-field layout including self with real group ID (matching the pinned client; alternative 13-field
    layout noted as open question for play test).
  - **`pst 1`:** 1 s timer refreshes member HP/MP/buff bars while in a group.
  - **`pidx`:** broadcast to map on join, leave, disband and map entry.
- **Loot share (`gop 8`, leader only, default `ByOrder`):**
  - Plugs into `rewards::drops::owner` (D104 seam).
  - `ByOrder`: round-robin over **group members on the same map instance** (fixing off-map drop bug); yellow chat line
    to group; owner-only pickup for 30 s.
  - `Everyone`: killer owns drop; any group member may pick up during the 30 s window; yellow chat line to group.
- **Experience share (`systems/rewards`):**
  - Implements the official formula (alive members on the same map instance; `memberLevel * N / sumLevels` scaled by
    `69/120` (N=2) / `52/120` (N=3) for level XP and `75/120` / `60/120` for job XP, ÷3 when first damager is outside
    the group). Multipliers live in `progression.toml` `[groups]` so they are live-reloadable.

## Friends & Blacklist (D162)

Realm-owned state with shard-side `systems/friends` and per-player blacklist cache in `World`'s side table.

- **Packets:** `fins <1|2|0> <id>`, `fdel <id>`, `blins <id>`, `bldel <id>`, `btk <id> <text>`; S→C `finit`, `blinit`,
  `finfo`, `talk`, `dlg`.
- **Rules:**
  - `finit` and `blinit` are **always** sent at login, even when empty (fixing ref defect).
  - Cross-channel online status: login/logout pushes `finfo <id>.<1|0>.<name>` + chat notice to all online friends on
    every channel.
  - Limits from `social.toml`: `max_friends = 50`, `max_blacklist = 50`.
  - Friend accept/delete writes/deletes **both rows in one DB transaction** (no half-friendships). Table stores
    `(character_id, related_character_id, relation_type)` and resolves current character names dynamically (no stale
    names after rename).
  - Blacklisting (`blins`) works for offline or other-channel characters too (fixing ref defect), while still refusing
    self, existing friends, spouse, and family members.
  - `Spouse` (`5`) and `HiddenSpouse` (`2`) relation types are supported as a read-only seam (shown in `finit`,
    refused by `fdel` and `blins`).
  - Blacklist blocks: whisper, speaker, group invite/accept, friend invite, family invite, trade request, and notes
    (owner question 7).

## Families & Family Warehouse (D163, D164)

Realm-owned state with shard-side `systems/families` and shard-local family cache in `World` (feeding `in`, `c_info`,
`gidx` and `rules::stats`).

### Core, progression and upgrades (D163)

- **Founding (`n_run 23 0` → `inbox #glmk^ 14 1 191` → `glmk <name>`):**
  - Checked against Mimi Mentor's dialog & reach (D131/D132).
  - Official client rules: party of **3** on the same map near the NPC, none in a family or on rejoin cooldown, all
    with `class != Adventurer` (Phase 9 seam for Act 1-1 quest, owner question 6), name 3–20 chars matching
    `^[a-zA-Z0-9_\-\*]+$`, case-insensitive unique (`LOWER(name)` unique index), founder pays **200,000 gold**.
  - Committed atomically via **`SaveWith`** (founder's gold + `families` + 3 `family_members` rows in one transaction;
    founder = Head, 2 party members = Deputies; initial faction random Angel/Demon applied to all 3).
- **Disband (`n_run 23 1` / `%Familydisband` → `qna #glrm^1` → `glrm`):** Head only; **refused if family warehouse is
  non-empty** (prevents orphaned items); sets `family_left_at` on members and sends `fclear` + `gidx` reset.
- **Commands & packets:** `%Familyinvite`, `%Familyleave` (→ `qna #gleave` → `gleave`), `%Familydismiss`,
  `%Familydisband`, `%Familyhead`, `%Familydeputy`, `%Familykeeper`, `%Familyshout`, `%Notice`, `%Today`, `%Gender`
  (family-only broadcast, fixing channel-wide leak), `%Title`, `%Familymembers`; plus `gjoin` (2-step dialog),
  `glist`, `fauth`, `fmg` (with `qna` confirmation for Head transfer), `fhis_cts` → `ghis` (newest 200, fixed trim),
  `today_cts` → `today_stc` (level ≥ 30, once per UTC day).
- **Authoritative checks on Realm:** all rank limits (1 Head, max 2 Deputies), capacity checks (unique `character_id`
  on `family_members`), permission checks (`fauth`), and the **24-hour rejoin cooldown** (`rejoin_cooldown_hours = 24`
  in `families.toml`, owner question 6) are enforced on the Realm.
- **Presence & look:** `gcon` on login/logout, `gidx` map broadcast on join/leave/rank/level change, `in` and `c_info`
  family fields populated, `gmbr` without the stray `)` bug.
- **FXP & levels 1–20:** level table in `families.toml`; FXP awarded on member level-up (> 20 multiple of 10: `level × 20`),
  hero level-up (`hero × 20`), and GM `$family.xp`; `ghis` logs level-ups, joins/leaves, rank/right changes, quotes,
  and equipment > +4 / SP > +7 upgrade successes.
- **Upgrades (official Salim shop, `menu = 5`, `n_run 1602..1605` also supported):**
  - Head buys upgrades from Salim with gold via **`SaveWith`** (atomic gold + `family_upgrades` row).
  - Importer extended to keep `Item.dat` family-upgrade DATA fields (`min_level`, `prev_vnum`, `upgrade_type`,
    `upgrade_level`); values live in `families.toml`.
  - **No free achievement upgrades and no Act 4 resistance upgrades** (official client rules).
  - Effects wired:
    - Attack/defence L1–L6 (+1/2/4/6/8/10%): feeds `rules::stats` (`dmg.total.family` + received reduction) for family
      members **and their companions**, reconciled on upgrade purchase and content reload.
    - Potion regen L1–L3 (+5/10/15%): read by `systems/inventory` potion `u_i`.
    - Member capacity 50 → 70 → 100 and warehouse capacity 0 → 21 → 49.
    - Food/snack & teleport/ship discounts stored as clean hooks for future systems.
- **Seams:** `fmi` sends empty list + `FamilyProgress` event seam for Phase 10–11 missions/achievements; `fmp` lists
  highest owned passive upgrades; `guri 750` family faction egg seam; `frank_cts` ignored.

### Family warehouse (D164, owner question 2)

Built as an atomic durable escrow using `SaveWith` — eliminating the multi-process duplication/loss bugs that forced
two references to disable it.

- **Packets:** `n_run 1600` (open, checks NPC dialog & reach, capacity > 0, `Put` right, not busy/trading → `f_stash_all`),
  `n_run 1601` / `fslog_cts` (history → `fslog_stc`, newest 200), `f_deposit`, `f_withdraw`, `f_repos`, `f_stash_end`,
  `f_stash`.
- **Rules:** tradable, sellable, unbound, non-specialist, non-quest items; stack merge up to 9999; withdraw checks
  requested amount (not whole stack) and refuses on full inventory (never overflows to mail); permissions (`Put` /
  `PutAndWithdraw`) verified on Realm.
- **Durability & audit:** deposit = character save (`sent` to `"family"`) + `family_warehouse_items` upsert in one
  transaction (`SaveWith`); withdraw = character save (`received` from `"family"`) + warehouse row delete/update in one
  transaction (`SaveWith`); `f_repos` updates warehouse rows atomically on Realm. Held answers until stored.

## Mail: Notes & Parcels (D165)

Realm-owned state with shard-side `systems/mail`. Official NosTale has **no player-to-player item mail**: players send
text notes (`pst`), while parcels (`pcl`) come only from the system (GM commands, rewards, future activities).

- **Notes (`pst` C→S, `post` S→C):**
  - `pst 1` send (safe parsing, no crash on missing body; title ≤ 30, body ≤ 200; 5 s cooldown; self-check
    case-insensitive; target looked up in DB, offline OK; blacklist check blocks notes from blacklisted senders, owner
    question 7; limits: 50 inbox + 50 outbox in `social.toml`), `pst 2` delete, `pst 3` read.
  - `post 1` list entry (sent at login and pushed live cross-channel on send), `post 2` delete ack, `post 5` content
    with sender's look snapshot (`-1 0 <hair>` matching the pinned client).
  - Properly persisted two-sided delete (`deleted_by_sender` / `deleted_by_receiver` columns in `mail_notes`; row
    pruned when both deleted).
- **Parcels (`pcl` C→S, `parcel` S→C):**
  - `parcel 1` pushed at login and live cross-channel on arrival; per-session sequential ID mapped to DB `parcel_id`.
  - Stores full `ItemInstance` + `Lines` v3 + original `item_id` in `mail_parcels`.
  - `pcl 2` claim: checks inventory space (else `parcel 5`), reserves on Realm, commits atomically via **`SaveWith`**
    (marks parcel claimed/deleted + inserts item into character + `received` item event in one transaction), holds
    `parcel 2` until stored.
  - `pcl 5` delete: marks deleted and logs `destroyed` in audit (`parcel 7`).
  - GM `$mail.parcel <player> <vnum> [amount]` creates a parcel atomically (with `created` + `sent` to `"mail"` audit
    lineage).

## Trade (D166)

Channel/shard-local in `systems/trade`, with `eqinfo 5 <i>` answered by `systems/inventory` reading `Interaction.trade`
from `world` (zero cross-system dependency).

- **Packets:** `req_exc <1..5> [id]`, `exc_list` (C→S and S→C, fixing missing space after equipment entry),
  `exc_close <0|1>`, `gbex 0 <gold> 0 0` on window open (owner play-test check), `eqinfo 5 <i>` (fixing off-by-one),
  `dlg` invite prompt.
- **Rules:**
  - Same map instance (open question: official range check), base maps only, not busy (`Ctx::busy`, open window, dead,
    already trading), **10 s combat lockout** (last hit given/taken), blacklist (both ways) and `ExchangeBlocked`
    (`gop 1`) checked.
  - `exc_list`: at most 10 items from Equipment/Main/Etc; **duplicate `(pocket, slot)` refused** (fixes dupe bug);
    non-zero bank gold refused (until bank exists); `CannotTrade`, bound, worn, and destroyed items refused; once
    registered, locked until confirm or cancel.
  - Walking is refused while trading; trade closes on `req_exc 4`, decline, death, map change, disconnect, or if either
    side becomes busy.
  - Confirm (`req_exc 3` from both): re-validates item existence, `CannotTrade` (post-reload), **exact net inventory
    space** for both sides (counting freed slots and stack merging; never overflows to mail), and **net gold** ≤
    `max_gold` for both sides.
- **Durability & audit:** applies both sides in one step, logs `sent`/`received` item events (split-then-send for
  partial stacks) and `gold_events` (`trade <id>`), holds both clients' answers (`exc_close 1`, `ivn`, `gold`), and
  commits in **one transaction** via `Outbound::SaveJoint`.

## Bazaar (D167)

Realm-owned listings and search index with shard-side `systems/bazaar`.

- **Opening & medals:**
  - NPC `n_run 60` (dialog & reach check) or `c_skill` (with active medal, refused on non-base maps or while busy) →
    `wopen 32 <medal 0|1|2> <hours>` + notice `msg`; `c_close` closes window.
  - Medals (`bazaar.toml`: vnums 5060–5062, 9066–9068; 30/7/1 days): `u_i` handler activates timed `bazaar_medal_until`
    (refused if one is already active), persisted in `characters.extra` v5 + `Ledger`, login chat notice when active.
- **Official numbers (`bazaar.toml`, matching client texts & client fee formula):**

| Rule | No medal | Medal |
|---|---|---|
| Max active listings | 30 | **100** (client text CS 11840) |
| Amount per listing | 1..999 | 1..999 |
| Unit price | 1..1,000,000 | no unit cap |
| Total price | ≤ 100,000,000 | ≤ 1,000,000,000 |
| Durations | 1 day | 1 / 7 / 15 / 30 days |
| Listing fee | 500 (≤ 100k), 100k (≥ 20M), else `floor(total × 0.005)` | `clamp(floor((total − total % 2000) × days × 0.0005), 50, 10_000)` |
| Sale fee (at claim) | **5% of sold total** (fixing broken ref formula) | 0 |
| Page size | 30 | 30 |

- **Packets:** `c_blist`/`rc_blist` (with embedded `e_info` body), `c_reg`/`rc_reg 1`, `c_slist`/`rc_slist` (including
  the client's double space `rc_slist <page>  0`), `c_buy`/`rc_buy`, `c_scalc`/`rc_scalc`, `c_mod` (with `qna`
  confirmation and listing fee recompute, owner question 5), `c_close`, `c_skill`.
- **Search & rules:**
  - In-memory index on Realm (category/subcategory tree in `bazaar.toml`, global sort fixing ref per-vnum sort,
    vnum-list name search, level/rarity/upgrade filters, 30/page, 1 s / 3 s throttle).
  - Specialist cards: **allowed** if unbound and not destroyed (matching client's Specialist category; configurable in
    `bazaar.toml`, owner question 4).
  - Expiry: listings past `expires_at` show status 3 (red) and cannot be bought; storage retention configurable in
    `bazaar.toml` (default `none` = kept until claimed so value is never destroyed, owner question 5).
  - Full inventory on buy or claim **refuses** (CS 11841, never overflows to mail); gold past `max_gold` on claim
    **refuses** (CS 11835, never falls back to bank).
- **Concurrency, durability & audit:**
  - All operations serialized by Realm with reservations (two concurrent cross-channel buyers or buy-vs-claim settle in
    arrival order).
  - `c_reg`, `c_buy`, `c_scalc` and `c_mod` each commit atomically in **one transaction** via `SaveWith` (character
    snapshot + `bazaar_listings` insert/update/delete), with `sent`/`received` item events, `gold_events`, and held
    client answers. Seller gets live cross-channel sale notification when online.

## Content and Reload (D168)

Format **6**:

| Kind (`ContentKind`) | Source | File | Reload policy |
|---|---|---|---|
| `SocialRules` | curated + ref configs | `social.toml` (chat limits/cooldowns/scope, invite timeout, friend/blacklist/note limits, mute texts) | `ReadAtUse` |
| `FamilyRules` | `Item.dat` + ref configs | `families.toml` (FXP levels 1–20, creation fee, rejoin cooldown, upgrade effects & caps, FXP awards) | `families`: `ReadAtUse`; `stats`: `Reconcile` (upgrade bonuses) |
| `BazaarRules` | ref configs + client texts | `bazaar.toml` (medal vnums/durations, limits, fee formulas, category/subcategory tree, throttle, storage retention, allow SP) | `ReadAtUse` |

- Existing files extended: `progression.toml` (`[groups]` EXP multipliers), `world.toml` (`[[chat_links]]` for
  NosVille↔Cylloan colours 30/31).
- Importer: `importer game-data` keeps `Item.dat` family-upgrade DATA fields and medal effect/duration lines;
  `importer reference-data` converts `families.toml` and `bazaar.toml` tables once; `importer check` validates every
  table (increasing FXP levels, valid upgrade vnums/prereqs, fee bounds, category trees, non-zero limits).
- Synthetic content: adds Mimi Mentor / Salim / Bazaar NPC dialogs & shops, speaker/medal items, family upgrade items,
  and small `social.toml`, `families.toml`, `bazaar.toml`.

## Persistence (Migrations 0007–0009)

- **Migration 0007** (Batch A, contract):
  - `item_events.kind` CHECK extended with `'sent'`, `'received'`.
  - `character_relations` (`character_id`, `related_character_id`, `relation_type`, PK `(character_id, related_character_id)`,
    FKs to `characters`, index on `related_character_id`).
  - `characters.extra` bumped to version **5** (full `CharacterOptions` bitset, `muted_until`, `bazaar_medal_until`,
    `family_left_at`; version 4 reads cleanly with defaults).
- **Migration 0008** (Batch B, contract):
  - `families` (id, name with case-insensitive `UNIQUE (LOWER(name))`, level, experience, faction, head_gender, notice,
    rights columns, version, deleted_at), `family_members` (`character_id UNIQUE` FK, family_id FK, authority, title,
    daily_message, daily_message_day, experience, joined_at, last_online_at), `family_upgrades` `(family_id, vnum)` PK,
    `family_logs` (id, family_id, kind, actor, arg1, arg2, arg3, at), `family_warehouse_items` `(family_id, slot)` PK
    with `item_id UNIQUE`, full item fields & lines, `family_warehouse_logs`.
  - `mail_notes` (id, sender_id, receiver_id, title, message, sender_look jsonb, is_opened, deleted_by_sender,
    deleted_by_receiver, sent_at), `mail_parcels` (id, receiver_id, sender_name, gift_type, `item_id UNIQUE`,
    item_snapshot jsonb, created_at, claimed_at, deleted_at).
- **Migration 0009** (Batch C, contract):
  - `bazaar_listings` (id, seller_id, `item_id UNIQUE`, item_snapshot jsonb, amount, sold_amount, price_per_item,
    is_package, used_medal, duration_days, listed_at, expires_at, gold_held, sale_fee_rate, version).

## GM Commands & Agent Toolkit

| Command (`$` alias) | Parameters | Does | Owner |
|---|---|---|---|
| `chat.mute` (`mute`) / `chat.unmute` (`unmute`) | `<player> [<minutes>]` | sets/clears persisted mute | chat |
| `chat.shout` (`shout`) | `<message>` | cross-channel GM shout (`msg 2` + yellow `say`) | chat |
| `family.xp` (`fxp`) / `family.inspect` | `<family> <amount>` / `<family>` | adds FXP / inspects family & warehouse | families |
| `mail.parcel` (`parcel`) | `<player> <vnum> [amount]` | sends a durable system parcel | mail |
| `bazaar.medal` (`medal`) | `<player> <days \| 0>` | sets/clears medal for tests | bazaar |
| `audit.realm` (`audit_realm`) | — | verifies cross-character transfers & escrows | runtime |

- **Multi-client scenarios (`crates/scenario`, `crates/testkit`):** extend the Luau runner and simulator to drive
  multiple headless clients across **multiple channels** in one script (e.g. `quick_login(fixture, { channel = 2 })`),
  plus `world.fail_saves(n)` covering `SaveJoint` and `SaveWith`.
- **Scenario suites** (both simulator and live modes, golden transcripts, `audit.check` + `audit.realm` clean):
  - `scenarios/chat/` (map say, linked map, cross-channel whisper, blocked whisper, speaker & item speaker, hero, GM
    shout, +10/+21 cross-channel shout, mute on every channel, `gop` persistence & `stat` bits);
  - `scenarios/groups/` (invite/accept/decline/timeout, leader succession, disband, `pinit`/`pst`/`pidx`, `ByOrder`
    same-map round-robin, `Everyone` pickup, official group EXP share);
  - `scenarios/friends/` (invite/accept/refuse, delete, blacklist, cross-channel `finfo` & `btk`, empty login lists);
  - `scenarios/families/` (founding with party of 3 + gold atomicity, invite/join/leave/kick/disband, ranks/`fauth`/`fmg`,
    notice/quote/`ghis`, cross-channel chat & shout, FXP & levels, Salim upgrades + stat sheet + companion bonus,
    atomic warehouse deposit/withdraw/move + save failure/retry + disband blocked while non-empty);
  - `scenarios/mail/` (notes send/read/delete/persistence/blacklist/limits, cross-channel live delivery, parcel
    atomic claim + full inventory refusal + save failure/retry + delete);
  - `scenarios/trade/` (invite/accept/decline/cancel, `exc_list`, duplicate-slot refusal, net space & gold checks,
    combat lockout, `eqinfo 5`, atomic joint save, save failure/retry, disconnect with held answer, `audit.realm`);
  - `scenarios/bazaar/` (NPC + medal opening, list/search/filter/sort/modify/buy/claim, concurrent cross-channel buy
    race, buy-vs-claim race, price-changed refusal, expiry, save failure/retry, `audit.realm`).

### Budgets

| Budget | Ceiling | Measured by | Runs |
|---|---|---|---|
| `player_entity_bytes` | 640 (unchanged) | `World::player_bytes` | every PR |
| `social_bytes_per_player` | 256 (first measure × 1.5) | side tables + `Ledger` | every PR |
| `bazaar_bytes_per_listing` | 512 (first measure × 1.5) | Realm in-memory search index | every PR |
| `realm_step_p99_us` | 500 µs (100 bots, 500 listings) | Realm step histogram | nightly |
| `joint_trade_ms` p99 | 60 ms | swarm trade against PostgreSQL | nightly |

## Tasks and Batches (D170)

Three batches, one council (all three reviewers at high) and one pull request into `dev` per batch. At most two
compiling agents run at once (the two build slots).

### Batch A: Realm core, durability, chat, groups & friends (`feature/social-core`)

#### 8.1 Content format 6: social, family and bazaar rules (contract: content format 6)

- **Delivers:** `SocialRules`, `FamilyRules`, `BazaarRules` content kinds + validation + views + probe mutations;
  `[groups]` in `progression.toml`; `[[chat_links]]` in `world.toml`; importer updates for `Item.dat` family-upgrade
  DATA fields and medal effects + reference-data conversion for `families.toml` and `bazaar.toml`; synthetic content
  additions; content repository commit on `dev`. Spec: `docs/spec/content/{format,import,reload}.md`.
- **Owns:** `crates/content-kinds`, `crates/content`, `tools/importer`, `synthetic-content/`, content repo `dev`.
- **Depends on:** nothing.
- **Branch:** `feature/social-data`.
- **Effort:** medium.

#### 8.2 Realm coordinator, joint & realm durability, transfer audit, multi-channel scenarios (contract: `realm`, `shard`, `game-api`, migration 0007, recorder 14)

- **Delivers:** `crates/realm` (online directory, cross-channel routing/broadcasts, friends/blacklist store hooks,
  reservation framework, fault containment); `Outbound::{Realm, SaveJoint, SaveWith}`, `Inbound::Realm`, `Ctx::realm`,
  `Registrar::realm_answer`; `Runtime` dedicated `realm-0` thread + realm write-behind worker; `Simulator`
  deterministic realm step + multi-channel Luau client support; recorder format 14; migration 0007 (`item_events`
  `sent`/`received`, `character_relations`, `characters.extra` v5); `save_characters` (joint) & `save_character_with`
  (realm) in Postgres + memory stores + shared repository suite; ordered `audit.check` + `audit.realm`; Phase 7's
  +10/+21 upgrade shouts switched to `RealmAudience::AllExcept`; `Ledger` slots for options/mute/medal/cooldown;
  `World` side tables for invitations, groups, and social cache. Spec: `docs/spec/realm/coordinator.md`,
  `docs/spec/economy/{durability,audit}.md`, `docs/spec/world/saves.md`, `docs/spec/toolkit/{recorder,scenarios}.md`.
- **Owns:** `crates/realm`, `crates/shard`, `crates/runtime`, `crates/game-api`, `crates/persistence`, `crates/world`
  (`items/events.rs`, `interaction.rs`, `progress.rs`, side tables), `crates/testkit`, `crates/scenario`, upgrade shout
  line in `crates/systems/upgrades`.
- **Depends on:** 8.1's first commit (`SocialRules`).
- **Branch:** `feature/social-realm`.
- **Effort:** high (concurrency, atomic multi-entity persistence, simulator determinism, recorder).

#### 8.3 Options (`gop`), chat & friends/blacklist (contract: `packets` chat/friends/glued prefixes)

- **Delivers:** glued prefix dispatch (`/`, `;`, `:`, `!`, `%`) + speaker-less `say 1 -1` (`packets.md` Q9); `gop`
  moved from `companions` to `presence` with `stat` option bits & events; `systems/chat` (map `say`, linked maps,
  cross-channel whisper with pre-echo checks, speaker + item speaker `sayitemt`, hero chat, GM `$shout`, `$mute`/
  `$unmute` enforced everywhere); `systems/friends` (`fins`/`fdel`/`blins`/`bldel`/`finit`/`blinit`/`finfo`/`btk`/
  `talk`, atomic friend rows, Spouse seam, cross-channel presence); `scenarios/{chat,friends}/`. Spec:
  `docs/spec/chat/chat.md`, `docs/spec/social/{options,friends}.md`, `docs/spec/world/packets.md`.
- **Owns:** `crates/systems/chat`, `crates/systems/friends`, `gop`/`stat` in `crates/systems/presence` & `companions`,
  `crates/packets/src/{chat,friends}.rs`, `crates/realm` friends/chat modules, `scenarios/{chat,friends}/`.
- **Depends on:** 8.2's first commit.
- **Branch:** `feature/social-chat-friends`.
- **Effort:** medium.

#### 8.4 Groups & drop/EXP sharing

- **Delivers:** `systems/groups` (`pjoin` 0/1/3/4 + 5/6/7 seam, `pleave`, `gop 8`, `pinit` 11-field, `pst 1` 1 s timer,
  `pidx`, invite timeout, join-order leader succession, disband at 1, group chat `;`); `rewards::drops::owner`
  `ByOrder` (same-instance round-robin) and `Everyone` pickup; official group EXP share in `systems/rewards`;
  `scenarios/groups/`. Spec: `docs/spec/social/groups.md`, `docs/spec/rewards/{drops,experience}.md`.
- **Owns:** `crates/systems/groups`, `crates/packets/src/groups.rs`, group hooks in `crates/systems/rewards`,
  `scenarios/groups/`.
- **Depends on:** 8.2's first commit.
- **Branch:** `feature/social-groups`.
- **Effort:** medium.

### Batch B: Families & Mail (`feature/families-mail`)

#### 8.5 Families core, progression, upgrades & atomic warehouse (contract: migration 0008, `packets` families)

- **Delivers:** `systems/families` + `crates/realm` family & warehouse modules + migration 0008 (family tables);
  founding (`n_run 23 0`, `glmk`, party of 3, 200k gold via `SaveWith`), disband (`glrm`, blocked if warehouse
  non-empty), `%` commands + `gjoin`/`gleave`/`glist`/`fauth`/`fmg`/`fhis_cts`/`today_cts`, ranks/rights/notice/quote/
  `ghis`, cross-channel family chat (`:`) & shout, `gcon`/`gidx`/`in`/`c_info` family fields, 24 h rejoin cooldown,
  FXP & levels 1–20, Salim's upgrade shop (`menu = 5`, `n_run 1602..1605`) via `SaveWith`, attack/defence bonus on
  `rules::stats` (players & companions) + potion regen bonus, member/warehouse caps, faction stored & applied, atomic
  family warehouse (`n_run 1600/1601`, `f_deposit`/`f_withdraw`/`f_repos`/`f_stash_end`/`fslog_cts` via `SaveWith`),
  `fmi`/`guri 750` seams, `$family.*` commands, `scenarios/families/`. Spec: `docs/spec/families/{families,warehouse}.md`,
  `docs/spec/stats/sheet.md`, `docs/spec/shops/shops.md`.
- **Owns:** `crates/systems/families`, `crates/packets/src/families/`, `crates/realm` family module, family tables in
  `crates/persistence` (migration 0008), family source in `crates/rules/src/stats/`, `in`/`c_info` family fields in
  `presence`, family shop listing in `shops`, potion bonus in `inventory`, `scenarios/families/`.
- **Depends on:** Batch A merged into `dev`.
- **Branch:** `feature/families-core`.
- **Effort:** high (atomic family warehouse, creation/upgrade durability, authoritative Realm state machine).

#### 8.6 Mail: notes & atomic parcels (contract: migration 0008 mail tables, `packets` mail)

- **Delivers:** `systems/mail` + `crates/realm` mail module + migration 0008 (mail tables, merged cleanly with 8.5);
  Notes (`pst`/`post` send/read/delete, 30/200 limits, 5 s cooldown, 50 inbox/outbox, cross-channel push, offline
  delivery, look snapshot, persisted two-sided delete, blacklist check); Parcels (`pcl`/`parcel` system-only items with
  full `ItemInstance`/`Lines` v3, atomic claim via `SaveWith`, full inventory refusal, delete with `destroyed` audit);
  `$mail.parcel` command; `scenarios/mail/`. Spec: `docs/spec/mail/{notes,parcels}.md`.
- **Owns:** `crates/systems/mail`, `crates/packets/src/mail.rs`, `crates/realm` mail module, mail tables in
  `crates/persistence`, `scenarios/mail/`.
- **Depends on:** Batch A merged into `dev`.
- **Branch:** `feature/families-mail-post`.
- **Effort:** medium.

### Batch C: Trade & Bazaar (`feature/trade-bazaar`)

#### 8.7 Trade: atomic two-player exchange (contract: `packets` trade)

- **Delivers:** `systems/trade` (`req_exc 1..5`, `exc_list`, `exc_close`, `gbex 0 <gold> 0 0`, duplicate-slot guard,
  bank-gold non-zero refusal, net space & net gold checks, 10 s combat lockout, movement freeze, death/map/logout
  cancel, atomic joint save via `SaveJoint`, `sent`/`received` + `gold_events` + held answers for both); `eqinfo 5` in
  `systems/inventory`; `scenarios/trade/` (including save fail/retry, disconnect with held answer, `audit.realm`).
  Spec: `docs/spec/trade/exchange.md`.
- **Owns:** `crates/systems/trade`, `crates/packets/src/trade.rs`, `eqinfo 5` in `crates/systems/inventory`, trade
  freeze hook in `crates/systems/movement`, `scenarios/trade/`.
- **Depends on:** Batch A merged into `dev` (can run after Batch B or rebased on `dev`).
- **Branch:** `feature/trade-exchange`.
- **Effort:** high (two-character durable transaction & audit invariants).

#### 8.8 Bazaar: NosBazaar with medals, search index & atomic escrow (contract: migration 0009, `packets` bazaar)

- **Delivers:** `systems/bazaar` + `crates/realm` bazaar module & in-memory search index + migration 0009
  (`bazaar_listings`); `n_run 60` + `c_skill` + `wopen 32` + `c_close`; medals `u_i` (5060–5062, 9066–9068) & login
  notice; `c_blist`/`rc_blist`, `c_reg`/`rc_reg`, `c_slist`/`rc_slist`, `c_buy`/`rc_buy`, `c_scalc`/`rc_scalc`,
  `c_mod` (`qna` + fee); official limits & fees + fixed 5% sale fee; global sort; SP cards allowed if unbound & not
  destroyed; atomic `SaveWith` escrow + realm reservations for concurrent cross-channel buys/claims; `$bazaar.medal`;
  `scenarios/bazaar/` + `bazaar_bytes_per_listing` & `joint_trade_ms` budgets. Spec: `docs/spec/bazaar/bazaar.md`.
- **Owns:** `crates/systems/bazaar`, `crates/packets/src/bazaar.rs`, `crates/realm` bazaar module, migration 0009 &
  bazaar repo in `crates/persistence`, `scenarios/bazaar/`.
- **Depends on:** Batch A merged into `dev` (rebased onto Batch B before PR).
- **Branch:** `feature/trade-bazaar-market`.
- **Effort:** high (cross-channel concurrent escrow economy, search index, medals, durability).

## Order and Parallelism

| Step | Tasks |
|---|---|
| A1 | 8.1 content ∥ 8.2 realm + durability + audit (from 8.1's first commit) |
| A2 | 8.3 options + chat + friends ∥ 8.4 groups + rewards (both from 8.2's first commit) |
| A3 | Batch A: `xtask verify`, council (3× high), fix, PR into `dev`, Greptile 5/5 + CI green, merge |
| B1 | 8.5 families + atomic warehouse ∥ 8.6 mail (notes + atomic parcels) |
| B2 | Batch B: `xtask verify`, council (3× high), fix, PR into `dev`, Greptile 5/5 + CI green, merge |
| C1 | 8.7 trade (atomic joint save) ∥ 8.8 bazaar (atomic escrow + medals + search) |
| C2 | Batch C: `xtask verify`, council (3× high), fix, PR into `dev`, Greptile 5/5 + CI green, merge; Phase 8 dossier & play test |

## Done when

- `cargo xtask verify` passes on all three batch branches and CI is green.
- Full content (format 6) passes `importer check` and the live-reload probe passes for every new part and rollback.
- `scenarios/{chat,groups,friends,families,mail,trade,bazaar}/` (including multi-channel tests and save-failure retries)
  pass twice in the simulator with equal golden transcripts and once live; `audit.check` and `audit.realm` are clean
  after every scenario.
- `player_entity_bytes` stays ≤ 640; new budgets (`social_bytes_per_player`, `bazaar_bytes_per_listing`) are measured
  and enforced.
- The owner, in the real client on the live server: tests map chat, cross-channel whisper, speaker, GM shout and mute;
  toggles `gop` options and sees them persist; forms a group, shares loot and EXP; adds/blocks friends across channels
  and chats with `btk`; founds a family with 3 players, changes ranks/rights, buys Salim upgrades, uses family chat and
  warehouse; sends/reads/deletes notes and claims a GM parcel; completes a player-to-player trade; activates a
  NosMerchant Medal, lists, searches, modifies, buys and claims items on NosBazaar across channels; runs `$audit` and
  `$audit_realm` cleanly.

## Changes to `docs/plan.md`

Made with this plan: §5 adds `crates/realm` and `systems/{chat,groups,friends,families,mail,trade,bazaar}`; §9 records
joint two-character saves, character-plus-realm escrow transactions, `sent`/`received` item events and `audit.realm`;
§14 item 8 made concrete with scope, seams and the three batches.

## Decisions

| # | Question | Answer |
|---|---|---|
| D153 | Realm-wide state owner | Deterministic `crates/realm` (online directory separate from `Hub.presences`, routing, friends, families, mail, bazaar, reservations); own OS thread in Runtime with bounded inbox and per-request fault containment; deterministic step after each shard round in Simulator; recorder format 14. *Brain proposal (plan §3).* |
| D154 | Cross-channel messages & shouts | `Outbound::Realm` / `Inbound::Realm`, `Ctx::realm`, `Registrar::realm_answer`, `RealmAudience`; moves GM `$shout` and Phase 7's +10/+21 upgrade shouts onto realm broadcasts (settling Phase 7 Q5). *Brain proposal.* |
| D155 | Transfer lineage & audit | `ItemEventKind::{Sent, Received}` (migration 0007); keep item IDs across transfers (split-then-send for partial stacks); ordered per-character audit trail + `audit.realm` escrow/transfer pairing; escrowed items live in owner tables, never nullable `items.character_id`. *Brain proposal (plan §9).* |
| D156 | Multi-entity durability | Trade: `Outbound::SaveJoint` + `save_characters` (one TX, ascending ID locks, deletes before upserts, joined until stored). Bazaar/Mail/Family: `Outbound::SaveWith` + `save_character_with` (one TX for character + optimistic-versioned realm rows; Realm reserves before and finalizes on `WriteDone`). Cross-channel transfers are always two escrow steps. *Brain proposal (plan §9).* |
| D157 | `Player` 640-byte budget | Preserved: trade in boxed `Interaction`, options/medal/mute/cooldown in boxed `Ledger` (`characters.extra` v5), invitations/groups/social cache in `World` side tables (`social_bytes_per_player` budget). *Brain proposal.* |
| D158 | Social options (`gop`) | One owner in `systems/presence`, preserving client checkbox polarity for `gop 1..17`, synced in `stat`, persisted in `extra` v5; `companions` reads `auto_revive` from `world`; `groups` handles `gop 8` via event. *Brain proposal.* |
| D159 | Glued prefixes & speaker-less `say` | Channel dispatcher splits glued `/`, `;`, `:`, `!`, `%` prefixes; `Speech` supports `say 1 -1` (`packets.md` Q9). *Brain proposal; protocol fact.* |
| D160 | Chat rules | From the two official-behaviour chat references (not the custom chat server): `say` 60 chars + data-driven linked-map chat; whisper with pre-echo receiver checks and case-insensitive lookup; group `;` 60 chars; family `:` cross-channel without double delivery; friend `btk` cross-channel, not offline-stored; speaker & item speaker consumed after validation (default realm-wide, configurable); hero chat; persisted `$mute` enforced on every channel. *Owner (sources, 2026-12-07); brain for defaults.* |
| D161 | Groups | Channel-local `systems/groups`, max 3, `pjoin` 0/1/3/4 (5/6/7 seam), 60 s invite timeout, join-order leader succession, immediate updates, 11-field `pinit` (pinned client), `pst 1` 1 s timer, `pidx`; `ByOrder` (same-instance round-robin) & `Everyone` in `rewards::drops`; official group EXP share in `rewards` (`progression.toml`). *Brain proposal.* |
| D162 | Friends & blacklist | Realm-owned `systems/friends`; always send `finit`/`blinit` at login; atomic two-row friend writes; live name resolution; limits 50/50; offline/cross-channel blacklisting allowed; Spouse read-only seam; blacklist enforced on whisper, speaker, invites, trade and notes. *Brain proposal.* |
| D163 | Families core & upgrades | Realm-owned `systems/families` (migration 0008); founding party of 3 at Mimi Mentor, 200k gold via `SaveWith`, class ≠ Adventurer seam, case-insensitive unique name; disband blocked if warehouse non-empty; `%` commands + window packets; Realm-authoritative rank/right/24 h cooldown checks; `ghis` 200 entries; FXP 1–20; official Salim upgrade shop via `SaveWith` (no free achievement upgrades, no resistance upgrades) wired to `rules::stats` & companions & potions; `fmi` & `guri 750` seams. *Brain proposal; official client data.* |
| D164 | Family warehouse | Included in Phase 8 Batch B as atomic durable escrow via `SaveWith` over `family_warehouse_items` with original item IDs and audit events; never overflows to mail. *Brain proposal (owner question 2).* |
| D165 | Mail (notes & parcels) | Notes (`pst`/`post`) text-only, 30/200 chars, 5 s cooldown, 50 inbox/outbox, persisted two-sided delete, blacklist checked, `-1 0 <hair>` preview. Parcels (`pcl`/`parcel`) system-only items with full `Lines` v3, atomic claim via `SaveWith` refusing on full inventory, delete audited, `$mail.parcel`. *Brain proposal.* |
| D166 | Trade | `systems/trade` (`req_exc`, `exc_list`, `exc_close`, `gbex 0`), `eqinfo 5` in `inventory`; duplicate slots & non-zero bank gold refused; exact net space & gold checks; 10 s combat lockout; walk frozen; atomic joint save via `SaveJoint`. *Brain proposal.* |
| D167 | Bazaar | `systems/bazaar` + Realm (migration 0009); `n_run 60` & `c_skill`, medals 5060–5062/9066–9068; official limits & fees (30/100 slots, 100M/1B total, fixed 5% sale fee); in-memory search index + global sort; SP cards allowed if unbound/not destroyed; expired kept until claimed (configurable); `c_mod` confirmation + fee; atomic `SaveWith` escrow + reservations. *Brain proposal.* |
| D168 | Content & reload | Format 6: `SocialRules`, `FamilyRules`, `BazaarRules`, `[groups]` in `progression.toml`, `[[chat_links]]` in `world.toml`, importer keeps `Item.dat` family-upgrade DATA & medal effects. *Brain proposal.* |
| D169 | Out of Phase 8 | Player personal shops (`m_shop`, owner question 1); family missions/achievements beyond empty `fmi`/counter seam; `frank_cts`; marriage flow beyond Spouse seam; bank/bank gold; `pjoin 5..7` return-point share beyond seam; Act 4 faction chat/eggs beyond stored faction; custom reference systems. *Brain proposal.* |
| D170 | How Phase 8 is cut | Three batches: A (`feature/social-core`: content, realm, durability, audit, options, chat, friends, groups); B (`feature/families-mail`: families, atomic warehouse, notes, atomic parcels); C (`feature/trade-bazaar`: trade, bazaar). New crates `crates/realm` and `crates/systems/{chat,groups,friends,families,mail,trade,bazaar}` (contract: crate graph). *Brain proposal.* |

## Questions only the owner can answer

Each takes the brain's recommendation until the owner says otherwise.

1. **Player personal shops (`m_shop`, `npc_req 1`, `buy 1`).** Not listed in `plan.md` §14 item 8, disabled in one
   reference, and Bazaar + Trade cover player selling. *Recommendation:* leave out of Phase 8 (easy follow-up batch if
   wanted).
2. **Family warehouse.** Two references disabled it because their multi-process design duplicated items. Our `SaveWith`
   escrow (already built for Bazaar and Parcels) makes it atomic and completes Salim's dialog. *Recommendation:* include
   it in Batch B.
3. **Speaker and hero chat scope.** Both chat references are single-channel; official is believed server-wide.
   *Recommendation:* server-wide (realm broadcast), configurable in `social.toml`.
4. **Specialist cards on NosBazaar.** The client has a 50+ subfilter Specialist category, while the references block
   SP cards. *Recommendation:* allow listing unbound, non-destroyed SP cards, configurable in `bazaar.toml`.
5. **Bazaar expired storage period and `c_mod` fee.** Client texts say expired items/gold vanish after storage time
   (no number given); one reference charges the listing fee again on `c_mod`, another drops it. *Recommendation:* keep
   expired listings until claimed (default `none`, configurable), and require `qna` confirmation + fee on `c_mod`.
6. **Family rejoin cooldown and Act 1-1 creation check.** Client texts conflict (24 h vs 3 days); Act 1-1 quests come in
   Phase 9. *Recommendation:* enforce 24 h (configurable in `families.toml`) and check `class != Adventurer` until
   Phase 9.
7. **Blacklist on map `say` and notes (`pst`).** References filter neither. *Recommendation:* keep map `say` unfiltered
   (official), and block notes from blacklisted senders (configurable).
8. **Play-test server for Phase 8.** Should Phase 8 play-testing run on this machine or on the VPS?
