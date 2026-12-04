-- A channel move's ticket is taken once (docs/spec/connection/sessions.md §3.1, council B S5): Ada follows her move
-- to channel 2 and leaves from there; following the same move again from her first client is refused, in both modes.
setup({ channels = 2 })
local ada = quick_login("ada")

world.command("channel.move", { channel = 2, player = "Ada" })
ada:expect("mz")
local moved = ada:follow()
assert_eq(moved.channel, 2, "on channel 2")
moved:leave()

local ok, why = pcall(function()
    return ada:follow()
end)
assert_eq(ok, false, "the ticket was used")
assert_eq(string.find(tostring(why), "followed already", 1, true) ~= nil, true, tostring(why))
