-- The game masters' ground commands (docs/spec/rewards/drops.md §5): `item.drop` (`$drop`) lays an item at the
-- player's feet for anyone (`drop` to the map, no owner); `ground.clear` (`$cleardrops`) takes the ground's items
-- (`out 9` each). Anyone may pick a dropped item up.
local k = quick_login("keeper")
local a = quick_login("ada")
k:received()
a:received()

k:send("$drop 1002 3")
local drop = a:expect("drop")
assert_eq({ drop.words[1], drop.words[5] }, { "1002", "3" }, "three potions on the ground")
assert_eq(k:expect("say").color, 12)
local answer = world.command("item.drop", { vnum = "1", player = "Keeper" })
assert_eq({ answer.amount, answer.name }, { 1, "Practice Sword" })
a:expect("drop")
local ok = pcall(world.command, "item.drop", { vnum = "1", amount = "2", player = "Keeper" })
assert_eq(ok, false, "a wearable is one")

answer = world.command("ground.clear", { radius = "3", player = "Keeper" })
assert_eq(answer.removed, 2, "both")
a:expect("out")
a:expect("out")
assert_eq(world.command("ground.clear", { player = "Keeper" }).removed, 0, "nothing left")
