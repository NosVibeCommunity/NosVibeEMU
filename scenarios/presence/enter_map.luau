-- Entering the world puts the character on its map, with the map join (docs/spec/world/entry.md), and nobody else
-- is there to see.
local ada = quick_login("ada")

local info = find(ada.join, "c_info")
assert_eq(info.name, "Ada", "c_info names the character")
assert_eq(info.character, ada.id, "c_info carries the character")
assert_eq(info.authority, 0, "a player has no authority")

local at = find(ada.join, "at")
assert_eq({ at.character, at.map, at.x, at.y }, { ada.id, 1, 12, 6 }, "at: the fixture's place")

local cmap = find(ada.join, "c_map")
assert_eq(cmap.entering, true, "c_map enters the map")
ada:expect_none("in")

local players = world.players()
assert_eq(#players, 1, "one player in the world")
assert_eq({ players[1].name, players[1].map, players[1].x, players[1].y }, { "Ada", 1, 12, 6 })
