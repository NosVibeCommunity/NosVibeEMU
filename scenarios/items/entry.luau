-- Entering the world lists every pocket and what is worn (docs/spec/items/packets.md §1-2): `exts`, one `inv` per
-- pocket in the reference server's order (before the map join: the golden transcript holds them), then the map
-- join's `equip`, `eq` and `pairy`. The geared fixture wears a sword +13 of rarity 7 with a shell and carved runes, a
-- damaged bow, armour +5 and a ring with a cellon, and carries a stack and spare armour; it relogs and sees the same
-- again.
local geared = quick_login("geared")

local function lines_of(client, header)
    local lines = {}
    for _, packet in client.join do
        if packet.header == header then
            table.insert(lines, packet.line)
        end
    end
    return lines
end

assert_eq(
    lines_of(geared, "equip"),
    { "equip 137 50 0.1.7.13.0.2 1.12.0.5.0.0 5.8.-2.0.0.0 7.30.0.0.0.0" },
    "the main weapon's and the armour's marks, then each worn item with its carved rune level"
)
local eq = find(geared.join, "eq")
assert_eq({ eq.worn, eq.main_weapon, eq.armor }, { "-1.12.1.8.-1.-1.-1.-1.-1.-1.-1", "137", "50" }, "eq")
assert_eq(lines_of(geared, "pairy"), { "pairy 1 " .. geared.id .. " 0 0 0 0" }, "no fairy")

geared:leave()
local again = login("geared")
assert_eq(
    find(again.join, "equip").line,
    "equip 137 50 0.1.7.13.0.2 1.12.0.5.0.0 5.8.-2.0.0.0 7.30.0.0.0.0",
    "the same after a relog"
)
