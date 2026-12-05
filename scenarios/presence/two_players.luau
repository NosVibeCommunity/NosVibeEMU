-- Players on one map see each other arrive; a player on another map sees nobody and nobody sees it
-- (docs/spec/world/visibility.md §1-2).
local ada = quick_login("ada")
local bo = quick_login("bo")

-- Bo, arriving, is told of Ada, who was there, with the appearing effect shown...
local seen = find(bo.join, "in")
assert_eq({ seen.name, seen.character, seen.x, seen.y }, { "Ada", ada.id, 12, 6 }, "Bo sees Ada")
assert_eq(seen.no_entry_effect, false, "the effect field of an in the joiner gets")

-- ...and Ada is told of Bo, as it looks: a martial artist (class 4), female (gender 1).
local arrived = ada:expect("in")
assert_eq(
    { arrived.name, arrived.character, arrived.x, arrived.y, arrived.class, arrived.gender },
    { "Bo", bo.id, 14, 6, 4, 1 },
    "Ada sees Bo"
)
assert_eq(arrived.no_entry_effect, true, "the effect field of the joiner's in")

-- Cy enters the field (map 2): nobody in the town hears of it, and it sees no player (only the field's monsters and
-- NPC: `in 3`, `in 2`).
local cy = quick_login("cy")
assert_eq(find(cy.join, "at").map, 2, "Cy is in the field")
for _, packet in cy.join do
    assert_eq(packet.header == "in" and packet.kind == 1, false, "Cy sees nobody")
end
ada:expect_none("in")
bo:expect_none("in")
