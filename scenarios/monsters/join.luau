-- A join of the field lists its monsters, then its NPC, after the players present (docs/spec/monsters/entities.md
-- §6): monsters 1 to 3 of kind 1, the NPC (ID 4) with its dialog. The walkers may stand anywhere (a live server keeps
-- the field open between scenarios, where earlier ones lured them away); placement 3, which stands still, stands on
-- its own cell.
local cy = quick_login("cy", { map = 2, x = 2, y = 18 })
local monsters, npcs = {}, {}
for _, packet in cy.join do
    if packet.header == "in" and packet.kind == 3 then
        table.insert(monsters, { packet.vnum, packet.id })
        if packet.id == 3 then
            assert_eq({ packet.x, packet.y }, { 12, 3 }, "placement 3 stands still")
        end
    elseif packet.header == "in" and packet.kind == 2 then
        table.insert(npcs, { packet.vnum, packet.id, packet.dialog })
    end
end
assert_eq(monsters, { { 1, 1 }, { 1, 2 }, { 1, 3 } }, "the field's monsters, in table order")
assert_eq(npcs, { { 2, 4, 7 } }, "the field's NPC")
