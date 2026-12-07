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
| S→C | family chat `spk 1 <id> 1 <name> <text>` (the sender's channel) and `say 1 -1 6 <<channel>>[<name>]:<text>` (other channels); a shout `msg 0`; outcomes `info` | reference |
| S→C | `in`'s family fields `<family>.-1 <name> … <family level>` and `c_info`'s `<family>.-1 <name>(<rank>) … <family level>` | reference |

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

## 4. Members

| Rule | Source |
|---|---|
| `%Familyinvite <name>`: the inviter must have the right (head, deputy, keeper with the invite right); the invited character online on any channel, in no family nor founding one, not blocking family invitations (`gop 3`), no blacklist between them, the family below its capacity (§8). The invited player's shard keeps the invitation (`[group] invite_timeout_ms`, 60 s) and asks twice: `gjoin 0` asks again, `gjoin 2` joins, `gjoin 1` refuses (the inviter told) | reference (two questions; capacity; `gop 3`); plan D161 (an expiry) |
| Joining runs the checks again on the realm, then the rejoin cooldown: **24 hours** (`[members] rejoin_cooldown_hours`) since the character last left a family (its ledger, `characters.extra`, and the realm's memory) | client (24 hours; the newer text); reference (configured, never checked: a defect) |
| `%Familyleave` asks (`qna #gleave`); `gleave` leaves: **the head may not**; the window cleared, the cooldown starts | reference (only the head refused) |
| `%Familydismiss <name>`: the head or a deputy dismisses a lower rank; never the head | reference |
| Entering the world: the realm sends the player's family (its summary cached, the notice shown `info --- Family notice --- <notice>`, `ginfo`, `gmbr`, `gexp`, `gmsg`, `fmp`, `fmi`) and tells the members online (`gcon <id>\|1` and `<name> (<rank>) has logged in.`); leaving: `gcon <id>\|0`, its last time online kept. The `in` a player's map gets at entry is drawn before the family's answer arrives: the `gidx` that follows corrects it | reference; ours (the order) |

## 5. Ranks and rights

| Rule | Source |
|---|---|
| `fmg <authority> <member> [1]`, `%Familydeputy <name>`, `%Familydeputy <old> <new>` (the two swap ranks), `%Familykeeper [Appointment\|Dismiss] <name>`, `%Familyhead <name>`: a head or deputy changes a lower rank to a rank below its own; only the head names deputies (at most `[members] max_deputies`, 2) | reference |
| Handing the family over: only the head, to a **deputy**, after its question (`qna #fmg^0^<id>^1`); the old head becomes a deputy | reference (the target a deputy; open question 3) |
| `fauth <rank> <action> <value>` (head and deputies): keepers (rank 2) 0 invite, 1 notice, 2 shout, 3 warehouse history (0 or 1), 4 warehouse (0 none, 1 put, 2 put and withdraw); members (rank 3) 0 warehouse history, 1 warehouse. Anything else refused. The history writes `action + 1` | reference (research 2 §1.5) |
| A new family's rights: keepers may invite, set the notice, shout, read the warehouse history and put; members read the warehouse history only | ours (open question 5) |
| `%Title <name> <0..23>` (head and deputies), `%Gender <0\|1>` (head: the gender `ginfo` shows): **to the family only** | reference (`%Gender` reached the whole channel: a defect) |

## 6. Talk

| Rule | Source |
|---|---|
| `:<text>`: cut to `[chat] family_max_chars` (60), trimmed; nothing outside a family or for an empty line; **a muted player is told and nothing is sent**; every member online on every channel: `spk 1 <id> 1 <name> <text>` on the sender's channel, `say 1 -1 6 <<channel>>[<name>]:<text>` on others | reference (the forms); plan D160 (the mute) |
| `%Familyshout <text>` (the right to shout; cut to `[texts] shout_max_chars`, 50; the mute checked): `msg 0 <Family> <name>: <text>` to every member online | reference (`msg` to the members); ours (the text's form, open question 4) |
| `%Notice [text]` (the notice right; cut to `[texts] notice_max_chars`): set, or cleared without text; the members told and their `ginfo` sent again (the notice with `^` for its spaces); shown at each entry | reference; client ("as soon as they log into the game") |
| `today_cts`: level ≥ `[texts] today_min_level` (30) and no quote this **UTC day** → `today_stc`; `%Today <text>` (cut to `[texts] today_max_chars`) writes it (`gmsg`, the history) | reference |

## 7. The history

| Rule | Source |
|---|---|
| `fhis_cts` → `ghis 0 <entry>…` then `ghis <entry>…`, at most 55 per line, newest first; each `<kind>\|<fields>\|<hours ago>` (rounded down): 1 `name\|quote` (spaces as `0x0B`), 4 `name\|xp`, 5 `level`, 6 `name\|level`, 7 `name\|vnum\|upgrade`, 8 `name\|rank\|action+1\|value`, 9 `actor\|rank\|member`, 10 `name`, 11 `inviter\|member`, 14 `name\|hero level` | reference (research 2 §1.6) |
| Each change written tells the members online `fhis_stc` | reference |
| Kept: the newest `[history] max_entries` (200) in the store; the realm holds them | reference (200) |
| Written: quotes, family experience from a game master, family level-ups, member level-ups that give experience, upgrades above **+4** (equipment) and **+7** (specialist cards: `Event::Upgraded`), rights, ranks, leaving, joining, hero level-ups | reference |

## 8. Experience, levels and upgrades

| Rule | Source |
|---|---|
| Levels 1 to 20 by the least experience of each (`[experience] levels`); `ginfo` shows the experience within the level over its span (the highest level's least at the top) | reference (research 2 §1.7) |
| Experience: a member's level-up above `level_up_above_level` (20) at each `level_up_step` (10) gives level × `level_up_factor` (20); a hero level-up hero level × `hero_level_up_factor` (20); `family.xp` (a game master). Each adds to the member's and the family's | reference |
| Upgrades are `Item.dat` items (`family_upgrade`: least family level, the upgrade before, kind, level), bought by **the head** from Salim (his shop, menu 5, or his `n_run 1602..1605`): the realm refuses owned, a family level too low, the upgrade before missing, and reserves it (one durable operation of a family at a time: the key `family <id>`, the family's `version` checked by the write); the gold is taken and saved with the upgrade's row in one write | client (Salim's texts: only the head buys); reference (the checks); plan D163 |
| Only the **highest level** of each kind applies: attack and defence (members and companions: `../stats/sheet.md` §3.9), potions (`+v` % of what a potion restores, not a full potion's maximum), warehouse slots (none without the upgrade), member capacity (`[members] base_capacity`, 50, without it); the values are `families.toml`'s, reconciled into each member's summary on a reload | client; reference (values) |
| Food and teleport upgrades are bought and stored, not applied (their systems are later phases) | ours |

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
4. **Shout and notice forms.** The `msg` text of a shout (`<Family> <name>: <text>`), the login notice's header and
   the cross-channel chat line (`<<channel>>[<name>]:<text>`) are not settled by a capture.
5. **A new family's rights.** No source gives them; ours are §5's.
6. **Faction.** Stored at founding; applying it to members (join, login) and the family eggs (`guri 750`, answered
   with a text) wait for Act 4.
7. **Missions and achievements** (`fmi`) are sent empty; the ranking (`frank_cts`) is ignored, as every reference does.
8. **Who may leave.** The client says neither the head nor "the Family Keepers" may leave; only the head is refused.
9. **Dismissing.** The client says the head kicks; the references let a deputy dismiss lower ranks too (kept).
