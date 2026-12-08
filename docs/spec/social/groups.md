# Groups

The groups system (`crates/systems/groups`, task 8.4, plan D161): parties of up to three players of one channel. Its
numbers are `social.toml`'s `[group]` and `[chat]` ([`../content/format.md`](../content/format.md) §2, "social"),
read at use. The groups and invitations live in the shard's social side tables (`world::social`, D157,
[`../realm/coordinator.md`](../realm/coordinator.md) §6); the drops and experience of a grouped kill are the
rewards system's ([`../rewards/drops.md`](../rewards/drops.md) §4a, [`../rewards/experience.md`](../rewards/experience.md)
§6b), the pickup's group rule the inventory's, and the party list's builder is shared with the companions
(`game_api::party`): the four read the same tables, none calls another.

"Reference" below is the reference servers' group handlers and packet extensions (research 1 §2: identical in the
three except where noted).

## 1. Packets

| Line | Direction | Fields | Source |
|---|---|---|---|
| `pjoin <type> <character>` | C→S | type 0 asked to join (an invitation), 1 invite, 3 accept, 4 decline, 5 share the return point, 6 accept it, 7 decline it (no 2: refused as malformed) | ref: `PJoinPacket`, `GroupRequestType` |
| `pleave` | C→S | — | ref: `PLeavePacket` |
| `;<text>` | C→S | group chat, the `;` glued to the text (`game_api::header_of`, D159) | ref: the group chat handler |
| `dlg #pjoin^3^<inviter> #pjoin^4^<inviter> <text>` | S→C | the invitation's dialog: Yes accepts, No declines | ref: the invitation event |
| `pinit <count> <entries>` | S→C | the team's mates first (`2|<id>|<kind>|<level>|<name>|-1|<vnum>|1|0|1|0`, as the companions send it), then every member in join order, the player too: `1|<character>|<slot>|<level>|<name>|<group>|<gender>|<class>|<morph>|<hero level>|0` | ref: `GeneratePInitPacket` (two references: self included, the group's number, 11 fields; Q1) |
| `pst 1 <character> <slot> <hp %> <mp %> <hp> <mp> <class> <gender> <morph>[ <card>.<level>]...` | S→C | another member's bar; the morph while transformed, else 0; each buff after a space, nothing after the morph without one | ref: `GeneratePartyUiPackets` |
| `pidx <group> 1.<character>...` | S→map | the group's tags over the members' heads, members in join order; `pidx -1 1.<character>` outside a group | ref: `GeneratePidx` |
| `spk 1 <character> 3 <name> <text>` | S→C | a group chat line (speak type 3) | ref: the group chat handler |

A member's **slot** is its place in join order + 3 (the pet's and the partner's slots come first). *Ref: the group
slot index ("offset of mates").* Packets: `crates/packets/src/groups.rs`, the party list `packets::companions::PartyList`
(its entries a team mate or a group member).

## 2. Invitations (`pjoin 0`, `1`)

Each `pjoin` first drops the invitations expired at its time.

| Rule, in order | Source |
|---|---|
| The target must be a player **of the inviter's channel** (a shard may run several channels: the shard is not enough), not the inviter; otherwise nothing | ref: the group action handler (channel-local groups; self dropped); plan D161 (channel-local; review R1-4) |
| The inviter blacklisted the target: `info This player is on your blacklist.`; the target blacklisted the inviter: `info You have been blocked.` (the shard's social cache, filled at entry by the realm) | ref: `BLACKLIST_INFO_BLOCKING`, `BLACKLIST_INFO_BLOCKED` |
| Both in groups (the same one too): `info You are already in a group!` | ref: `GROUP_INFO_ALREADY_IN_GROUP` |
| Either side's group full (`[group] max_members`, 3): `info Group is full.` | ref: `GROUP_INFO_FULL` (the reference checks the inviter's at the invitation and the target's at the acceptance; here both, both times) |
| The target blocks group invitations (`gop 5`, stored set): `info The player blocks group invites.` | ref: `GROUP_INFO_BLOCKED` |
| Then the invitation (an earlier one of the pair replaced) until now + `[group] invite_timeout_ms` (60 s), the dialog to the target, `info Group request sent to player <target>.` to the inviter | ref: the invitation event, `GROUP_INFO_REQUEST`; the deadline is ours (the references keep invitations forever: research §6 item 6; Q3) |

### 2.1 Acceptance (`pjoin 3 <inviter>`)

| Rule | Source |
|---|---|
| The invitation `inviter → accepter` is taken first; missing or expired: nothing | ref: the accept branch (removed first) |
| The checks of §2 again (both on the same channel, blacklist both ways, both in groups, a full group), **from the accepter's side** and told to it: the accepter blacklisted the inviter → `This player is on your blacklist.`; the inviter blacklisted the accepter → `You have been blocked.` | ref: the accept branch's checks; ours: the side (review R1-10) |
| The accepter blocks group invitations (`gop 5`) since it got the invitation: refused, silently (the invitation is gone). `gop 5` blocks the invitations a player **receives**, so it is the accepter's option that counts, never the inviter's | plan D161 (`GroupRequestBlocked` checked on both invite and accept; review R1-11); ours: no message (no source has one) |
| Whoever is in a group keeps it and the other joins it, last in join order; with neither, a new group of the inviter (leading) and the accepter, sharing by order | ref: the symmetric join, `CreateGroup(3, [sender, session], owner = sender)`, `PlayerGroup` default `ByOrder` |
| A new group: `info You are the group leader now!` to the inviter; the joiner `info You joined the group of player <leader>!`; then every member's `pinit` and every member's `pidx` to its map, **at once** | ref: `GROUP_INFO_ADMIN`, `GROUP_INFO_JOIN`; at once: the reference queues the change for its manager's tick (research §6 item 11) |

### 2.2 Refusal (`pjoin 4 <inviter>`)

The invitation goes and the inviter (on the decliner's channel) gets the yellow line `<name> refused your group request.` (`say 1 <inviter> 10`);
**also from a player already in a group** (the reference drops that refusal and keeps the invitation: research §6
item 7). Missing or expired: nothing. *Ref: `GROUP_CHATMESSAGE_REQUEST_REFUSED`.*

### 2.3 Expiry and exit

An invitation expires `invite_timeout_ms` after it was made (a deadline in game time, checked at each `pjoin` and at
the answer: no timer). A player leaving the world drops every invitation it made or got (`on_leaving_world`; the
reference keeps the target's: a defect).

### 2.4 The return point (`pjoin 5`, `6`, `7`)

Decoded and ignored: sharing a return point needs the return points (a later phase, D169). The reference: `5` asks
every other member (`dlg #pjoin^6^ #pjoin^7^`), `6` sets the sender's return point, `7` declines (research §2.7).

## 3. Leaving and succession

| Rule | Source |
|---|---|
| A member leaves on `pleave` and when it leaves the world (a disconnect, a channel move); **never on a map change** | ref: `PLeavePacketHandler`, the save on disconnect; the map join keeps the group |
| The leaver (still in the world): `msg 0 You left the group.`, its `pinit` (its team only) and `pidx -1 1.<id>` to its map | ref: `GROUP_INFO_LEFT` |
| One member left: the group disbands; that member gets `msg 0 Group disbanded.`, its `pinit` and `pidx -1` | ref: `GROUP_SHOUTMESSAGE_CLOSED` |
| A leader that left with two remaining: the **first remaining member in join order** leads and gets `info You are the new group leader!`; then each remaining member's `pinit` and `pidx` | ref: `GROUP_INFO_NEW_LEADER`; the reference picks `ElementAt(1)`, wrong once the leader is not first (research §6 item 8) |
| A group's number is never used again on the shard | ours (a stale bar timer finds no group) |

## 4. The party list, bars and tags

| Rule | Source |
|---|---|
| `pinit` is sent to every member at each change of its group (§2.1, §3); at a member's map join to it (the companions' map join slot sends it when the player has a team or a group) and to every other member | ref: `RefreshParty` on a group change and in the map join |
| A team change (a mate joins, leaves, transforms) sends the whole list (`game_api::party::send_list`): the group's members stay in it | ours (one builder; the reference generates the same string from both places) |
| `pst 1`: every second, each member gets one line per other member (in join order). One timer per group, scheduled when it forms and rescheduling itself while the group exists: a shard without groups does nothing | ref: `GroupManager.ProcessGroupRefresh` (every second) |
| `pidx`: a member's tags are broadcast to its map at a join, a leave and its map join; the joiner of a map is sent the tags of every other group with a member there (one line per group, in group order), found from the instance's players (never a walk over every group of the shard: plan §11) | ref: `BroadcastPidx`, the map join's broadcast; the joiner's lines are ours (Q5); review R1-13 |

## 5. Group chat (`;text`)

Outside a group: nothing. The text is trimmed (spaces and `^`), cut to `[chat] group_max_chars` (60) characters and
dropped when empty; a muted player gets `msg 0 You are muted.` and nothing is sent; otherwise every member, the sender
too, gets `spk 1 <sender> 3 <name> <text>`. Muted means the one mute rule of chat ([`../chat/chat.md`](../chat/chat.md)
§1, `Ctx::is_muted`): the stored `muted_until` after the shard's wall-clock now, so an expired mute no longer refuses.
*Ref: the group chat handler (no cut and no mute check there: defects, D160); `MUTE_SHOUTMESSAGE_YOU_ARE_MUTED`.*

## 6. Budgets

A player's group membership costs `size_of::<(PlayerKey, GroupId)>() + size_of::<PlayerKey>()` in
`social_bytes_per_player` (456): unchanged by this task (the group's sharing mode and turn are two bytes of the group
itself). `player_entity_bytes` is unchanged (640). The party list and the bars allocate per change and per second
(a member list copy and the entries), never on a hot path of a player without a group.

## 7. Share mode (`gop 8`)

The options' owner decodes `gop 8 <0|1>` and raises `Event::GroupSharingRequested` (D158); here: outside a group,
nothing; a member that does not lead gets `msg 0 You are not the group leader!`; the leader sets the mode (`1`:
`ByOrder`, `0`: `Everyone`) and every member gets `msg 0 Loot sharing: by order` or `msg 0 Loot sharing: everyone`.
*Ref: the option handler's group sharing.*

| Mode | Each drop of a kill whose rewards are a member's (its first damager on the instance, else the killer) | Pickup |
|---|---|---|
| `ByOrder` (a new group's) | the next member in turn **among those standing on the kill's instance** (the turn passes to the one after it; a member elsewhere is skipped, the turn kept when none stands there); every member gets `(Group) [<n>x <item>] for: <name>` in yellow | the owner alone for `[group] drop_owner_lock_ms` (30 s), then anyone |
| `Everyone` | the owner itself (a member; the reference gave the killer, who may be an outsider: review R1-5); every member gets `(Group) [<n>x <item>] for everyone` in yellow | any member of the owner's group at once; anyone after 30 s |

*Ref: the kill bonus (`GetNextOrderedCharacterId`, `GROUP_CHATMESSAGE_DROP_ORDERED` and `_SHARED`) and the pickup
handler (30 s; `Everyone` any member of the owner's group). The reference's turn counts members on other maps, who
then win drops no one can reach (research §6 item 10): here only members on the instance.* The rewards' and the
inventory's specs carry the details.

## 8. Commands

| Command (alias) | Parameters | Access | What |
|---|---|---|---|
| `group.list` (`groups`) | — | gm, read | every group of every shard: its number, share mode and members in join order (the first leads) |
| `group.sharing` (`sharing`) | `mode` (`by_order`, `everyone`) [`player`] | gm | what the player's `gop 8` asks (the event), until the options' owner sends it; the scenarios set the mode with it |
| `group.invite` (`pinv`) | `name` | player | the caller invites the player of that name on its channel (never another, also on the same shard: council R1-8), through `pjoin 0`'s path (§2: expired invitations first, the checks, the dialog, `info`); nobody of that name: `msg 0 User not found!`; in game only. *Reference server: `pinv` (a player's command; the group request event)* |

## 9. Tests

`crates/packets/tests/cases/groups.rs`: every packet against its reference layout and read back. `crates/world/tests/
economy.rs`: the turn skipping members elsewhere, the leader after a leave. `crates/systems/groups/tests`: the chat
cut, the bars' percentages; a muted member refused, `gop 5` refused, at the invitation and at the acceptance; two
channels of one shard never grouped; the acceptance's blacklist message from the accepter's side. `crates/systems/rewards/tests/rules.rs`: the
experience split. Scenarios `scenarios/groups/` (both modes): `invite` (invitation, refusal, expiry, acceptance,
`pinit`, `pidx`, `pst 1`, chat and its cut, both in groups), `succession` (the symmetric join, full, the leader's
succession, disband), `presence` (a map change keeps the group, a joiner sees the tags, a disconnect leaves and drops
the invitations), `sharing` (the experience split and a member on another map, by order skipping it, the leader-only
mode, `Everyone` pickup).

## 10. Open questions

1. **`pinit` member entries (research G1).** Two references (self included, the group's number, 11 fields) are
   followed, as the plan pins; the third, for a newer client, excludes self with `-1` and 13 fields. To check in the
   play test.
2. **Kick and leader transfer (G2).** No reference has a packet for them; none here.
3. **The invitation's timeout (G3).** 60 s is ours (`social.toml`); the official value is unknown. An expired
   invitation's answer gets no message (none of the references has one to send).
4. **Mute expiry.** *Settled (review R1-14):* group chat follows chat's one mute rule ([`../chat/chat.md`](../chat/chat.md)
   §1, `Ctx::is_muted`): the stored `muted_until` against the shard's recorded wall-clock now (deterministic), so an
   expired mute no longer refuses.
5. **The group in `in 1` and `c_info`.** Their `group` field stays `-1` (presence's): the joiner of a map gets the
   groups' `pidx` instead (§4). Whether the client needs the field too is for the play test.
6. **The share turn (G6).** Here the turn is kept across membership changes (pointing to the same member when one
   before it leaves); whether the official game resets it is unknown.
7. **Recordings.** A recording (format 14) does not carry the groups or invitations of the moment it starts: a
   recording started while groups exist replays without them. Recording them is a recorder format change (task 8.2's
   contract).
8. **A blocked-option or blacklist message to the accepter.** At the acceptance the checks' `info` goes to the
   accepter (the reference sends to the session that acted); whether the inviter is told too is unknown.
