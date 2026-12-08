-- `$goto` and `$summon` (docs/spec/toolkit/commands.md §7; the reference server's `goto` and `summon`): a game master
-- goes to a player's map and cell, or brings a player to its own, on the same channel; another channel is refused.
setup({ channels = 2 })
local ada = quick_login("ada")
local keeper = quick_login("keeper")
local cy = quick_login("cy")
local bo = quick_login("bo", { channel = 2 })
ada:received()
cy:received()

keeper:send("$goto Cy")
local join = keeper:expect_join()
local at = find(join, "at")
assert_eq({ at.map, at.x, at.y }, { 2, 5, 5 }, "the game master on Cy's map and cell")
assert_eq(keeper:expect("say").message, "Went to Cy on map 2 (5, 5).")

keeper:send("$summon Ada")
local arrived = find(ada:expect_join(), "at")
assert_eq({ arrived.map, arrived.x, arrived.y }, { 2, 5, 5 }, "Ada at the game master's place")
assert_eq(keeper:expect("say").message, "Summoned Ada to map 2 (5, 5).")

-- On the same map: a `tp`, no map change.
keeper:send("$tp 6 5")
keeper:expect("say")
cy:received()
keeper:send("$summon Cy")
local tp = cy:expect("tp")
assert_eq({ tp.id, tp.x, tp.y }, { cy.id, 6, 5 }, "Cy stands beside the game master")
assert_eq(keeper:expect("say").message, "Summoned Cy to map 2 (6, 5).")

keeper:send("$goto Bo")
local refused = keeper:expect("say")
assert_eq({ refused.color, refused.message }, { 11, "goto: the player is on another channel than yours: $changechannel first" })
keeper:send("$summon Bo")
assert_eq(keeper:expect("say").color, 11, "summon too")
bo:expect_none("at")
