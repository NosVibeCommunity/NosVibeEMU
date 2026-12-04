-- An invisible game master stays hidden across the link (docs/spec/world/visibility.md §1, §4): a player arriving
-- on the twin is not told of it, sees none of its moves nor its departure; the game master sees the player. Cy's
-- own turn afterwards is the first thing Cy gets.
local keeper = quick_login("keeper")
world.invisible("Keeper", true)
keeper:expect("eq")

local cy = quick_login("cy", { map = 5, x = 12, y = 6 })
for _, packet in cy.join do
    assert(packet.header ~= "in" and packet.header ~= "cl", "Cy is not told of the game master: " .. packet.line)
end
local seen = keeper:expect("in")
assert_eq(seen.name, "Cy", "the game master sees Cy")
assert_eq(keeper:expect("cl").words, { tostring(cy.id), "1", "0" }, "drawn as of the other map")

keeper:send("walk 9 6 0 14")
keeper:send("rest 1 1 " .. keeper.id)
keeper:leave()
cy:send("dir 3 1 " .. cy.id)
assert_eq(cy:expect_next("dir").id, cy.id, "nothing of the game master reached the twin before")
