-- A join of the field lists its monsters, then its NPC, after the players present, each on its placement's cell
-- (docs/spec/monsters/entities.md §6): monsters 1 to 3 of kind 1, the NPC (ID 4) with its dialog.
local cy = quick_login("cy", { map = 2, x = 2, y = 18 })
local monsters, npcs = {}, {}
for _, packet in cy.join do
    if packet.header == "in" and packet.kind == 3 then
        table.insert(monsters, { packet.vnum, packet.id, packet.x, packet.y })
    elseif packet.header == "in" and packet.kind == 2 then
        table.insert(npcs, { packet.vnum, packet.id, packet.x, packet.y, packet.dialog })
    end
end
assert_eq(monsters, { { 1, 1, 15, 8 }, { 1, 2, 20, 15 }, { 1, 3, 12, 3 } }, "the field's monsters")
assert_eq(npcs, { { 2, 4, 16, 1, 7 } }, "the field's NPC")
