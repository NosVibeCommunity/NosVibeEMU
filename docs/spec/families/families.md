# Families

Task 8.5 (`docs/plan/phase-8.md`, D163): the realm holds every family and decides every change of one; the shard
checks what is its own, applies its side of a durable operation and draws the windows. Code: `crates/realm/src/
families.rs` (the decisions, the warehouse plan) and `family_msg.rs` (the contract), `crates/systems/families` (the
packets, the `%` commands, the durable operations' shard side, the members' summaries), `crates/packets/src/families/`,
`crates/persistence/src/family.rs` and `postgres/families.rs` (migration 0008), `crates/runtime/src/family_convert.rs`
and `realm_host.rs` (the load), `crates/systems/shops/src/family.rs` (Salim's shop). Scenarios:
`scenarios/families/`. The warehouse: [`warehouse.md`](warehouse.md).

Sources: **reference** (the reference servers, research 2 §1, cross-checked where they differ), **client** (the
client's `npctalk.dat` texts and `Item.dat`), **plan**, **ours**.

## 1. Packets

| Dir | Line | Source |
|---|---|---|
| C→S | `glmk <name>`, `glrm [1]`, `gjoin <0\|1\|2> <inviter>`, `gleave`, `glist <unused> <0\|2>`, `fauth <rank> <action> <value>`, `fmg <authority> <member> [1]`, `fhis_cts`, `today_cts`, `frank_cts <kind>`, `:<text>`, `%<command> [arguments]`, `guri 750 …` | reference |
| C→S | `n_run 23 <0\|1> 2 <npc>` (Mimi Mentor), `n_run 1600..1605 0 2 <npc>` (Salim), `shopping`/`buy` at Salim's shop | client (`npctalk.dat`: dialogs 3 and 462) |
| S→C | `inbox #glmk^ 14 1 191`, `qna #glrm^1 …`, `qna #gleave …`, `qna #fmg^0^<id>^1 …`, `dlg #gjoin^0^<id> #gjoin^1^<id> …`, `dlg #gjoin^2^<id> #gjoin^1^<id> …` | reference |
| S→C | `gidx 1 <id> <family>.-1 <name>(<rank>) <level> 0\|0\|0` (`gidx 1 <id> -1 - 0` without one), `ginfo …`, `gmbr 0 …`, `gexp …`, `gmsg …`, `gcon <id>\|<0\|1>`, `ghis 0 …` / `ghis …`, `fhis_stc`, `fclear`, `today_stc`, `fmp …`, `fmi` | reference; `gmbr`'s join date as the client reads it (no stray `)`) |
| S→C | family chat `spk 1 <id> 1 <name> <text>` and `say 1 -1 6 [<name>]:<text>` (the sender's channel), `say 1 -1 6 <Channel: N>[<name>]:<text>` (other channels); a shout `msg 0`; outcomes `info` | reference; plan §Chat |
| S→C | `in`'s family fields `<family>.-1 <name> … <family level>` and its faction (`3` angel, `4` demon on a map of the factions, else `0`), and `c_info`'s `<family>.-1 <name>(<rank>) … <family level>` | reference |

Ranks (`FamilyAuthority`): head 0, deputy 1, keeper 2, member 3. Titles 0..23. History kinds (`FamilyLogType`) 1..15.
*Reference (research 2 §1.5).*

## 2. Founding

| Rule | Source |
|---|---|
| `n_run 23 0` at Mimi Mentor (within reach): a player in a family is told; a player not in a party of exactly `[create] party_size` (3) is told; else the name prompt (`inbox #glmk^ 14 1 191`), the window kept on the player | client (a party of three); reference (the prompt) |
| `glmk <name>` with the prompt open, within Mimi's reach, no durable answer held. Checked in order, each refused with its text before anything changes: the name (`[create] name_min_chars`..`name_max_chars`, 3 to 20, letters, digits, `_`, `-`, `*`); a party of exactly three; every member **has chosen a profession** (no adventurer) and stands within Mimi's reach; the founder's gold (`[create] fee`, 200,000) | client (a profession; 200,000 gold); reference (the name rule); ours (the reach of every member) |
| The realm then refuses: the founder in a family, a deputy in a family (`MemberInFamily`), a founding already reserved for any of them, the rejoin cooldown of any of them (§4), the name taken **without case**, a member offline. Else it reserves the founding (one at a time: the key `family 0`) with the family as it will be: number (the realm's next), level 1, the founder head, the two others deputies, the default rights (§5), a faction drawn by the shard (1 angel, 2 demon) | client (the applicant the head, the two others deputies; a fresh Power of Protection); reference (`RandomNumber(1, 3)`; their case-sensitive lookup was a defect) |
| The reservation reaches the founder's shard: the fee is taken through the gold path and the founder **saved with the family's rows in one write** (`SaveWith`); its answer (`gold`) held until stored. A failed save keeps both out (the retry stores both); a fee no longer there abandons the reservation | plan D163, D156 |
| Stored: the realm makes the family, each member's shard caches its summary (`FamilyChanged`: the sheet, the directory's profile), the map sees `gidx`, the members get the window's lines and `The family <name> has been founded!` | ours |
| The founders' faction is stored, not applied: the factions are Act 4's (open question 6) | ours |

## 3. Disbanding

| Rule | Source |
|---|---|
| `n_run 23 1`, `%Familydisband` or `glrm` without `1`: the head is asked (`qna #glrm^1`); anyone else is refused | reference |
| `glrm 1`: head only; **refused while the warehouse holds an item** (none may be lost with the family); then every member leaves (`fclear`, `gidx` to the map, its rejoin cooldown starts) and the family is soft-deleted (`deleted_at`): its name is free again | ours for the warehouse (the references orphan its items: a defect); reference (head only) |
| A disbanded family's name stays taken for a founding until the realm's write-behind has stored the disbanding (`RealmInbound::FamilyDisbanded`): the store's unique name index holds the old row until then, and a founding meeting it would park its founder's save. A disbanding the write-behind drops keeps the name held until the realm restarts | ours (PR #21 review) |

## 4. Members

| Rule | Source |
|---|---|
| `%Familyinvite <name>`: the inviter must have the right (head, deputy, keeper with the invite right); the invited character online on any channel, in no family nor founding one, not blocking family invitations (`gop 3`), no blacklist between them, the family below its capacity (§8). The invited player's shard keeps the invitation (`[group] invite_timeout_ms`, 60 s) and asks twice: `gjoin 0` asks again, `gjoin 2` joins, `gjoin 1` refuses (the inviter told) | reference (two questions; capacity; `gop 3`); plan D161 (an expiry) |
| The realm refuses an invitation, and an answer, while it has not read the relations (the blacklists) of either character: `Busy`, try again (it cannot tell; R1-10). The invitation keeps the family's capacity as the inviter's shard gave it (its members upgrade), which the answer is checked against (R1-1) | ours |
| Joining runs **every** check again on the realm (R1-10): the inviter still a member with the invite right, the invited character not blocking family invitations (`gop 3`), no blacklist either way, the family below its capacity; then the rejoin cooldown: **24 hours** (`[members] rejoin_cooldown_hours`) since the character last left a family (its ledger, `characters.extra`, and the realm's memory) | client (24 hours; the newer text); reference (configured, never checked: a defect) |
| `%Familyleave` asks (`qna #gleave`); `gleave` leaves: **the head may not**; the window cleared, the cooldown starts | reference (only the head refused) |
| `%Familydismiss <name>`: the head or a deputy dismisses a lower rank; never the head | reference |
| A character deleted on the character screen leaves its family (its row deleted, the history's leave line, the members online told; no rejoin cooldown kept). **A family's head is not deleted**: the character screen refuses (`The head of a family cannot be deleted: hand the family over or disband it first.`). Should one be deleted all the same (made head while its deletion ran), its first deputy (else its first member) by join time becomes the head (R1-2) | reference (a deleted character is removed from its family); ours (the head refused, the successor) |
| Entering the world: the realm sends the player's family (its summary cached, the notice shown `info --- Family notice --- <notice>`, `ginfo`, `gmbr`, `gexp`, `gmsg`, `fmp`, `fmi`) and tells the members online (`gcon <id>\|1` and `<name> (<rank>) has logged in.`); leaving: `gcon <id>\|0`, its last time online kept. The `in` a player's map gets at entry is drawn before the family's answer arrives: the `gidx` that follows corrects it | reference; ours (the order) |

## 5. Ranks and rights

| Rule | Source |
|---|---|
| `fmg <authority> <member> [1]`, `%Familydeputy <name>`, `%Familydeputy <old> <new>` (the two swap ranks), `%Familykeeper [Appointment\|Dismiss] <name>`, `%Familyhead <name>`: a head or deputy changes a lower rank to a rank below its own; only the head names deputies (at most `[members] max_deputies`, 2) | reference |
| Handing the family over: only the head, to a **deputy**, after its question (`qna #fmg^0^<id>^1`); the old head becomes a deputy. The two rows are written in **one transaction**, the old head's first, and the store keeps one head per family (`family_members_head_uniq`); a swap of two ranks too (R1-3) | reference (the target a deputy; open question 3); ours (the one write) |
| `fauth <rank> <action> <value>` (head and deputies): keepers (rank 2) 0 invite, 1 notice, 2 shout, 3 warehouse history (0 or 1), 4 warehouse (0 none, 1 put, 2 put and withdraw); members (rank 3) 0 warehouse history, 1 warehouse. Anything else refused. The history writes the keepers' numbers: a keeper's `action + 1`, a member's `action + 4` (4 warehouse history, 5 warehouse; R1-16) | reference (research 2 §1.5; the settings change's log) |
| A new family's rights: keepers may invite, set the notice, shout, read the warehouse history and put; members read the warehouse history only | ours (open question 5) |
| `%Title <name> <0..23>` (**the head only**: R1-15), `%Gender <0\|1>` (head: the gender `ginfo` shows): **to the family only** | reference (every `%Title` handler checks the head; `%Gender` reached the whole channel: a defect) |
| `gmbr`'s hours offline count from the step's wall-clock time when the realm's answer carries none (a notice, a title, a gender, a founding or an upgrade stored: the realm has no clock; R1-18) | ours |
| `gmbr`'s class of an online member is the directory's (a class changed since it came online shows at once); an offline member's is the one last known | ours (PR #21 review) |

## 6. Talk

| Rule | Source |
|---|---|
| `:<text>`: cut to `[chat] family_max_chars` (60), trimmed; nothing outside a family or for an empty line; **a muted player is told and nothing is sent**; every member online on every channel: `spk 1 <id> 1 <name> <text>` **and** `say 1 -1 6 [<name>]:<text>` on the sender's channel, `say 1 -1 6 <Channel: N>[<name>]:<text>` on others; each packet written once for all its receivers of a shard (R1-7) | reference (the forms; `INFORMATION_CHANNEL` is `Channel`); plan §Chat, §11 (encoded once), D160 (the mute) |
| `%Familyshout <text>` (the right to shout; cut to `[texts] shout_max_chars`, 50; the mute checked): `msg 0 <Family> <name>: <text>` to every member online | reference (`msg` to the members); ours (the text's form, open question 4) |
| `%Notice [text]` (the notice right; cut to `[texts] notice_max_chars`): set, or cleared without text; the members told and their `ginfo` sent again (the notice with `^` for its spaces); shown at each entry | reference; client ("as soon as they log into the game") |
| `today_cts`: level ≥ `[texts] today_min_level` (30) and no quote this **UTC day** → `today_stc`; `%Today <text>` (cut to `[texts] today_max_chars`) writes it (`gmsg`, the history) | reference |

## 7. The history

| Rule | Source |
|---|---|
| `fhis_cts` → `ghis 0 <entry>…` then `ghis <entry>…`, at most 55 per line, newest first; each `<kind>\|<fields>\|<hours ago>` (rounded down): 1 `name\|quote` (spaces as `0x0B`), 4 `name\|xp`, 5 `level`, 6 `name\|level`, 7 `name\|vnum\|upgrade`, 8 `name\|rank\|right\|value` (§5), 9 `actor\|rank\|member`, 10 `name`, 11 `inviter\|member`, 14 `name\|hero level` | reference (research 2 §1.6) |
| Each change written tells the members online `fhis_stc` | reference |
| Kept: the newest `[history] max_entries` (200) in the store; the realm holds them. Every line a member's request writes (leaving and dismissing too: R1-17) trims to the request's `max_entries`; a deletion's line (the realm reads no content) to the realm's 200 | reference (200) |
| Written: quotes, family experience from a game master, family level-ups, member level-ups that give experience, upgrades above **+4** (equipment) and **+7** (specialist cards: `Event::Upgraded`), rights, ranks, leaving, joining, hero level-ups | reference |

## 8. Experience, levels and upgrades

| Rule | Source |
|---|---|
| Levels 1 to 20 by the least experience of each (`[experience] levels`); `ginfo` shows the experience within the level over its span (the highest level's least at the top) | reference (research 2 §1.7) |
| Experience: a member's level-up above `level_up_above_level` (20) at each `level_up_step` (10) gives level × `level_up_factor` (20); a hero level-up hero level × `hero_level_up_factor` (20); `family.xp` (a game master). Each adds to the member's and the family's. **Every level passed counts**: a jump of several levels at once (29 → 31) gives level 30's too, each with its history line (R1-11) | reference; ours (the jump) |
| Upgrades are `Item.dat` items (`family_upgrade`: least family level, the upgrade before, kind, level), bought by **the head** from Salim (his shop, menu 5, or his `n_run 1602..1605`): the realm refuses owned, a family level too low, the upgrade before missing, and reserves it (one durable operation of a family at a time: the key `family <id>`, the family's `version` checked by the write); the gold is taken and saved with the upgrade's row in one write | client (Salim's texts: only the head buys); reference (the checks); plan D163 |
| Only the **highest level** of each kind applies: attack and defence (members and companions: `../stats/sheet.md` §3.9), potions (`+v` % of what a potion restores, not a full potion's maximum), warehouse slots (none without the upgrade), member capacity (`[members] base_capacity`, 50, without it); the values are `families.toml`'s and the upgrade items' `family_upgrade`, both reconciled into each member's summary on a reload (`FamilyRules` and `ItemAttributes`: `Reconcile`; R1-8) | client; reference (values) |
| Salim's `n_run 1602..1605` charge the shop row's price when it has one, else the item's, as his shop's window does; the shop's `buy` lists again and buys nothing under a listing older than the content (D136; R1-9) | reference (`shop item price ?? item price`); plan D136 |
| A player's `in` shows its family's faction (`3` angel, `4` demon) on a map flagged `faction` (Act 4), never a game master's; `0` elsewhere. `gidx` of an invisible game master reaches itself only (R1-12, R1-13) | reference |
| Food and teleport upgrades are bought and stored, not applied (their systems are later phases) | ours |
| `family.cooldown <player>` (`$familycooldown`, administrator): the rejoin cooldown ends: the leave the player's save carries is cleared (saved) and the realm forgets the one it remembers (`FamiliesRequest::ClearCooldown`); answered alike whether there was one (`had_cooldown`: the save's) | reference server: `family-cooldown <target>` (a game administrator's; "Player didn't had family any cooldown." when none: the realm's memory is asked here, not read) |

## 9. Texts

The outcome texts are ours, in English, where the briefs name no reference key (`crates/systems/families/src/
messages.rs`); the gold and room texts are the shops'.

## 10. Storage (migration 0008)

`families` (name unique without case among live families, the rights, `version`, `deleted_at`), `family_members`
(`character_id` primary key: one family per character), `family_upgrades`, `family_logs` (trimmed to the newest kept),
`family_warehouse_items`, `family_warehouse_logs`. Durable writes (founding, upgrades, the warehouse) ride the acting
character's save (`RealmWrite::Family`, one transaction, the version checked: a mismatch refuses the write, which is
retried); the rest is the realm's write-behind. The realm loads every live family at its start (`RealmRepository::
families`, one snapshot) and numbers new families above every stored one.

## 11. Open questions

1. **Founders' Act 1-1.** The client asks that the founders "completed Act 1-1"; no quest system yet (Phase 9): only
   the profession is checked.
2. **Rejoin cooldown.** The newer client text says 24 hours, an older one three days; 24 hours is configured.
3. **Head hand-over.** The client's text says the new head must be a "Family Keeper"; the references require a deputy
   (the old translation may call a deputy a keeper). A deputy is required.
4. **Shout and notice forms.** The `msg` text of a shout (`<Family> <name>: <text>`) and the login notice's header
   are not settled by a capture.
5. **A new family's rights.** No source gives them; ours are §5's.
6. **Faction.** Stored at founding and shown in `in` on the maps flagged `faction` (none before Act 4); an `in` sent
   again when a member joins or founds on such a map, and the family eggs (`guri 750`, answered with a text), wait
   for Act 4.
7. **Missions and achievements** (`fmi`) are sent empty; the ranking (`frank_cts`) is ignored, as every reference does.
8. **Who may leave.** The client says neither the head nor "the Family Keepers" may leave; only the head is refused.
9. **Dismissing.** The client says the head kicks; the references let a deputy dismiss lower ranks too (kept).
