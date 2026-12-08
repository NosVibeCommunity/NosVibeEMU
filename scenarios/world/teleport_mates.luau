-- A game master's `tp <x> <y>` on a player's own map takes its team mates along (docs/spec/toolkit/commands.md §7,
-- mismatch 6 of docs/plan/commands.md; the reference server's teleport on a map): each stands on the cell too, with a
-- `tp` the map sees. A player on the linked map (the twin, map 5, visibility.md §1) sees Ada's `tp`, never her mates':
-- their numbers are the town instance's (council R1-3).
local ada = quick_login("ada")
local keeper = quick_login("keeper")
local cy = quick_login("cy", { map = 5, x = 12, y = 6 })
local pet = world.command("mate.add", { vnum = 1, player = "Ada" })
local partner = world.command("mate.add", { vnum = 30, kind = "partner", player = "Ada" })
ada:received()
keeper:received()
cy:received()

keeper:send("$tp 9 6 Ada")
local own = keeper:expect("tp")
assert_eq({ own.kind, own.id, own.x, own.y }, { 1, ada.id, 9, 6 }, "Ada first")
local first = keeper:expect("tp")
local second = keeper:expect("tp")
-- The team's order: the partner, then the pet.
assert_eq({ first.kind, first.id, first.x, first.y }, { 2, partner.mate, 9, 6 }, "then her partner")
assert_eq({ second.kind, second.id, second.x, second.y }, { 2, pet.mate, 9, 6 }, "and her pet")
assert_eq(keeper:expect("say").message, "Teleported Ada to map 1 (9, 6).")
assert_eq(ada:expect("tp").id, ada.id, "Ada sees herself move")
assert_eq(cy:expect("tp").id, ada.id, "the twin sees Ada move")
cy:expect_none("tp")
