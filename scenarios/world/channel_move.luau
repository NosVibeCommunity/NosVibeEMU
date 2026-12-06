-- `channel.move` (docs/spec/world/channels.md §1): the world saves the player, then sends it `mz` (where to
-- reconnect, its slot) and `it 3`, and closes its connection; channel 1 sees it go. The client follows (`DAC` on
-- channel 2) and stands where the save put it. The address in `mz` is the server's (the simulator's is made up).
setup({ channels = 2 })
local ada = quick_login("ada")
local bo = quick_login("bo")

ada:send("walk 13 6 0 14")
ada:expect("cond")
local asked = world.command("channel.move", { channel = 2, player = "Ada" })
assert_eq({ asked.player, asked.character, asked.channel }, { "Ada", ada.id, 2 })

local mz = ada:expect("mz")
assert_eq(mz.slot, 0, "the character's slot")
assert_eq(ada:expect("it").mode, 3, "to Port Alveus")
assert_eq(bo:expect("out").id, ada.id, "channel 1 sees Ada go")

local moved = ada:follow()
assert_eq(moved.channel, 2, "on channel 2")
assert_eq(moved.id, ada.id, "the same character")
local at = find(moved.join, "at")
assert_eq({ at.map, at.x, at.y }, { 1, 13, 6 }, "where the save put her")
for _, packet in moved.join do
    assert_eq(packet.header == "in" and packet.kind == 1, false, "nobody on channel 2")
end
bo:expect_none("in")
