-- Speed from an item (docs/spec/stats/api.md §2; D70): boots with 19.4 (movement speed +2) put on raise the speed of
-- the sheet; the player gets `cond` with it, its walks are checked at it, and the others see it in its `mv`. Taken
-- off, the class's base speed again.
local boots = [==[
[[item]]
id = 2003
name = 1
pocket = "equipment"
kind = "fashion"
slot = "boots"
effects = [{ bcard = "19.4", first = 2 }]
]==]
assert_eq(content.edit({ ["items/02.toml"] = boots }).result, "applied", "fast boots")
local k = quick_login("keeper")
local a = quick_login("ada")
k:received()
local made = world.create_item("Keeper", 2003)
k:read_until("ivn")
k:send("wear " .. made.slot .. " 0")
local cond = k:expect("cond")
assert_eq(cond.speed, 16, "14 + 2")
assert_eq(world.player("Keeper").speed, 16, "the server has it")
assert_eq(k:stats("move.speed.flat").stats[1].total, 2, "the boots' 19.4")
k:send("walk 12 6 0 16")
assert_eq(k:expect("cond").speed, 16, "the walk is checked at the new speed")
assert_eq(a:expect("mv").speed, 16, "Ada sees it")
k:send("remove 4 0")
assert_eq(k:expect("cond").speed, 14, "the base speed again")
