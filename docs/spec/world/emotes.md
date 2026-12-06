# Emotes

A player's emote: the client's `guri` of kind 10, answered with the emote's effect for the map. Code:
`crates/systems/presence` (`emote`); the packet is `packets::chat::Guri`. Who is on a map is
[`visibility.md`](visibility.md).

## 1. Packets

| Packet | Rule | Source |
|---|---|---|
| `guri <kind> [<argument> [<user> [<data> [<rest>…]]]]`, client | One header for many client actions, told apart by `kind`; presence owns the header. Kind 10 is an emote: `guri 10 1 <user> <emote>`, `user` the player's character ID or one of its mates' client ID, `emote` the emote's number. Every other kind is ignored for now (the bar's `guri 5 …`, `guri 2`: no handler needs them yet) | reference server: the guri packet (type, argument, user, data, the rest) and its handler; owner's play test 6 (2026-12-06: `guri 10 1 3 984`, `guri 5 1 3 50 3`, `guri 2`) |
| `eff <type> <id> <effect>`, server, to the map | The emote's effect on its user: `eff 1 <character> <effect>` for the player, `eff 2 <client id> <effect>` for its mate | reference server: the emote handler (the effect broadcast) |

## 2. Rules

| Rule | Source |
|---|---|
| The effect of an emote: 973 to 999 are effects 5072 to 5098 (`+ 4099`), 1000 is 5116 (`+ 4116`), 9000 to 9028 are 5117 to 5145 (`− 3883`); any other number is no emote: nothing is sent | reference server: the emote handler |
| The user is the player itself, or one of its own mates on its map instance; any other ID sends nothing | reference server: the emote handler (the player, else its mate of that ID) |
| The effect goes to the whole map instance (with its linked instance: `Audience::Map`), the player included | reference server: the effect broadcast to the map |
| An invisible game master's emote sends nothing | reference server: the guri handler (nothing while invisible) |

## 3. Open questions

1. **Players who block emotes.** The reference sends the effect to everyone on the map but the players whose option
   "emotes blocked" is on (`gop 12`); that option is not kept yet (`gop` handles only the automatic revivals), so
   everyone sees every emote.
2. **Busy players.** The reference ignores every `guri` of a player in an exchange, with a shop open, shopping, or with
   a warehouse or the bazaar open; none of those exist yet.
