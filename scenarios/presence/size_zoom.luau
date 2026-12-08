-- `player.size` (`$size`) and `player.zoom` (`$zoom`): game master overrides (D175, docs/spec/world/visibility.md §5).
-- The size: `char_sc` to the map, in `in` for a player arriving later and in `c_mode`; the zoom: `guri 15` to the
-- player. Both kept across a map change (the join's `c_mode`, `char_sc` and `guri 15`), back to normal with `off`.
local k = quick_login("keeper")
local a = quick_login("ada")
k:received()
a:received()

k:send("$size 30")
assert_eq(k:expect("char_sc").line, "char_sc 1 " .. k.id .. " 30", "to itself")
assert_eq(a:expect("char_sc").line, "char_sc 1 " .. k.id .. " 30", "to the map")
assert_eq(k:expect("say").color, 12)

-- A name is not a size (PR #23 review): red, with the usage; nothing changes.
k:send("$size Ada")
assert_eq(k:expect("say").color, 11, "a size is a number or off")
a:expect_none("char_sc")

k:send("$zoom 40")
assert_eq(k:expect("guri").line, "guri 15 40 0 0", "the camera zoom")
a:expect_none("guri")

-- A player arriving later sees the size in `in`.
local b = quick_login("bo")
for _, packet in b.join do
    if packet.header == "in" and packet.name == "Keeper" then
        assert_eq(packet.size, 30, "in carries the size")
    end
end

-- Kept across a map change.
world.teleport("Keeper", 2, 3, 18)
local join = k:expect_join()
assert_eq(find(join, "c_mode").words[7], "30", "c_mode's size")
local function after_join(header)
    local got = nil
    for _, packet in join do
        if packet.header == header then
            got = packet
        end
    end
    return got or k:expect(header)
end
assert_eq(after_join("char_sc").line, "char_sc 1 " .. k.id .. " 30", "the size again")
assert_eq(after_join("guri").line, "guri 15 40 0 0", "the zoom again")

-- Back to normal.
local answer = world.command("player.size", { size = "off", player = "Keeper" })
assert_eq({ answer.player, answer.size }, { "Keeper", 100 })
assert_eq(k:expect("char_sc").line, "char_sc 1 " .. k.id .. " 100")
assert_eq(world.command("player.zoom", { zoom = "off", player = "Keeper" }).zoom, 0)
assert_eq(k:expect("guri").line, "guri 15 0 0 0", "the client's own zoom")
world.teleport("Keeper", 1, 10, 6)
join = k:expect_join()
assert_eq(find(join, "c_mode").words[7], "100", "normal size")
for _, packet in join do
    assert(packet.header ~= "char_sc" and packet.header ~= "guri", packet.line)
end
k:expect_none("guri")
k:expect_none("char_sc")

local ok = pcall(world.command, "player.size", { size = "0", player = "Keeper" })
assert_eq(ok, false, "size 0 is refused")
