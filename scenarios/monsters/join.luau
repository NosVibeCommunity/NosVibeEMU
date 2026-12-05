-- A join of the field lists its monsters, then its NPC, after the players present (docs/spec/monsters/entities.md
-- §6): monsters 1 to 3 of kind 1, the NPC (ID 4) with its dialog. They may have walked since the field opened (a live
-- server keeps it open between scenarios): each stands within the wander radius (3) of its placement's cell, and
-- placement 3, which stands still, on its own.
local cy = quick_login("cy", { map = 2, x = 2, y = 18 })
local spawns = { { 15, 8 }, { 20, 15 }, { 12, 3 }, { 16, 1 } }
local function near(packet)
    local home = spawns[packet.id]
    return home ~= nil and math.abs(packet.x - home[1]) <= 3 and math.abs(packet.y - home[2]) <= 3
end
local monsters, npcs = {}, {}
for _, packet in cy.join do
    if packet.header == "in" and packet.kind == 3 then
        assert_eq(near(packet), true, "monster " .. packet.id .. " near its placement")
        table.insert(monsters, { packet.vnum, packet.id })
        if packet.id == 3 then
            assert_eq({ packet.x, packet.y }, { 12, 3 }, "placement 3 stands still")
        end
    elseif packet.header == "in" and packet.kind == 2 then
        assert_eq(near(packet), true, "the NPC near its placement")
        table.insert(npcs, { packet.vnum, packet.id, packet.dialog })
    end
end
assert_eq(monsters, { { 1, 1 }, { 1, 2 }, { 1, 3 } }, "the field's monsters, in table order")
assert_eq(npcs, { { 2, 4, 7 } }, "the field's NPC")
