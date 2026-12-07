-- The +10 shout goes to every channel through the realm (D154; docs/spec/upgrades/equipment.md §10 Q1,
-- docs/spec/realm/coordinator.md §4): the player who upgraded sees its own copy with its held answer; a player of the
-- same channel on another map and a player of the other channel see it at once. The synthetic table stops at +2: the
-- scenario's own table reaches +10 (one gold row per level).
setup({ channels = 2 })
local rows = {}
for n = 0, 9 do
    rows[#rows + 1] = string.format("[[upgrade]]\nupgrade = %d\ngold = 100\nmaterials = [{ item = 1200, amount = 1 }]\n", n)
end
local table_text = "[protection]\nscroll = 1204\nreinforcement_amulet = 1209\nrelease = 1260\n"
    .. "gold_scroll = { item = 1205, percent = 50, materials = [1200] }\n\n"
    .. table.concat(rows, "\n")
assert_eq(content.edit({ ["upgrades/equipment.toml"] = table_text }).result, "applied", "rows up to +9")

local smith = quick_login("smith")
local cy = quick_login("cy")
local ada = quick_login("ada", { channel = 2 })
assert_eq(ada.channel, 2)
smith:received()
cy:received()
ada:received()

world.teleport("Smith", nil, 18, 3)
smith:expect("tp")
world.command("player.gold", { amount = "1000", player = "Smith" })
world.create_item("Smith", 1, 1, 0, 9)
world.create_item("Smith", 1200, 5)
smith:received()
smith:send("n_run 2 0 2 1")
assert_eq(smith:expect("wopen").line, "wopen 1 0")

-- +9 to +10: the player's answer (its own shout among it) waits for the save; the others see the shout at once.
world.command("upgrade.force", { outcome = "success", player = "Smith" })
smith:send("up_gr 1 0 0")
local shout = "msg 5 Congratulations! Smith has upgraded their Practice Sword to +10!"
assert_eq(cy:expect("msg").line, shout, "the same channel, another map")
assert_eq(ada:expect("msg").line, shout, "the other channel")
local answer = smith:read_until("shop_end")
local own = 0
for _, packet in ipairs(answer) do
    if packet.line == shout then
        own = own + 1
    end
end
assert_eq(own, 1, "the player's own copy, once, with its answer")
cy:expect_none("msg")
ada:expect_none("msg")
assert_eq(world.audit("Smith").clean, true)
