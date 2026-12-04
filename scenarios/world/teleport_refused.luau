-- `player.teleport` refuses a map that does not exist, a cell that is not walkable and a player nobody plays
-- (docs/spec/toolkit/commands.md §7); the player stays.
local ada = quick_login("ada")
ada:received()

local function refused(map, x, y, name)
    local ok, why = pcall(world.teleport, name or "Ada", map, x, y)
    assert_eq(ok, false, "refused")
    return tostring(why)
end
assert(string.find(refused(99), "no such map", 1, true), "a map that does not exist")
assert(string.find(refused(1, 0, 0), "not walkable", 1, true), "the town's wall")
assert(string.find(refused(nil, 4, 4), "not walkable", 1, true), "a pillar of the town")
assert(string.find(refused(1, 5, 5, "Nobody"), "not found", 1, true), "nobody plays Nobody")

ada:expect_none("tp")
ada:expect_none("c_map")
local stays = world.player("Ada")
assert_eq({ stays.map, stays.x, stays.y }, { 1, 12, 6 })
