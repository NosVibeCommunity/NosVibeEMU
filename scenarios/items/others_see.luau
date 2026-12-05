-- Others see what a player wears (docs/spec/items/packets.md §4): wearing and taking off show the map the new `eq`,
-- and the fairy's `pairy`; a newcomer's `in` draws the items and the fairy.
local w = quick_login("wardrobe")
local ada = quick_login("ada")
w:expect("in")

w:send("wear 0 0")
local eq = ada:expect_next("eq")
assert_eq({ eq.character, eq.worn }, { w.id, "-1.-1.1.-1.-1.-1.-1.-1.-1.-1.-1" }, "the sword drawn")
ada:expect_none("pairy")

w:send("wear 5 0")
assert_eq(ada:expect_next("eq").worn, "-1.-1.1.-1.-1.40.-1.-1.-1.-1.-1", "and the fairy")
assert_eq(ada:expect_next("pairy").line, "pairy 1 " .. w.id .. " 4 1 30 0", "a fire fairy of 30 %")

local bo = quick_login("bo")
local seen
for _, packet in bo.join do
    if packet.header == "in" and packet.character == w.id then
        seen = packet
    end
end
assert_eq(
    { seen.worn, seen.fairy_flag, seen.fairy_element, seen.main_weapon },
    { "-1.-1.1.-1.-1.40.-1.-1.-1.-1.-1", 4, 1, "0" },
    "the newcomer draws them"
)

w:send("remove 10 0")
assert_eq(ada:expect("eq").worn, "-1.-1.1.-1.-1.-1.-1.-1.-1.-1.-1", "the fairy taken off")
assert_eq(ada:expect_next("pairy").line, "pairy 1 " .. w.id .. " 0 0 0 0", "no fairy any more")
