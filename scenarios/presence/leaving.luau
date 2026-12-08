-- A player who leaves the world goes out of the others' view; a map nobody stands on idles out after the content's
-- idle time, 300 s in the synthetic content (docs/spec/world/visibility.md §3, runtime.md).
local ada = quick_login("ada")
local bo = quick_login("bo")
ada:expect("in")

bo:leave()
local out = ada:expect("out")
assert_eq({ out.kind, out.id }, { 1, bo.id }, "out names the player who left")
local players = world.players()
assert_eq(#players, 1, "one player left in the world")
assert_eq(players[1].name, "Ada")

ada:leave()
assert_eq(#world.players(), 0, "nobody in the world")
-- Channel 1's town (a live server may hold another channel's town warm from an earlier script).
local town = {}
for _, instance in ipairs(world.maps(1)) do
    if instance.channel == 1 then
        table.insert(town, instance)
    end
end
assert_eq(#town, 1, "the town stays open a while")
assert_eq(town[1].state, "warm")

time.advance(299999)
assert_eq(#world.maps(1), 1, "not yet")
time.advance(1)
assert_eq(#world.maps(1), 0, "the town idled out")
