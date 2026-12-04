-- The town (map 1) and its twin (map 5) are linked (docs/spec/world/visibility.md §1): the players of each see those
-- of the other, arriving with the entry effect shown both ways and a `cl` that draws them as invisible, and their moves
-- and departures.
local ada = quick_login("ada")
local cy = quick_login("cy", { map = 5, x = 12, y = 6 })
-- The twin is drawn on the town's grid (`at` names that client map); its name is its own.
assert_eq(find(cy.join, "c_map").name_id, 1005, "Cy is on the twin")

-- Cy is told of Ada across the link, then drawn her as invisible...
local seen = find(cy.join, "in")
assert_eq({ seen.name, seen.character, seen.no_entry_effect }, { "Ada", ada.id, false }, "Cy sees Ada, effect shown")
assert_eq(find(cy.join, "cl").words, { tostring(ada.id), "1", "0" }, "Ada drawn as invisible")
-- ...and Ada of Cy.
local arrived = ada:expect("in")
assert_eq({ arrived.name, arrived.character, arrived.no_entry_effect }, { "Cy", cy.id, false }, "Ada sees Cy, effect shown")
assert_eq(ada:expect("cl").words, { tostring(cy.id), "1", "0" }, "Cy drawn as invisible")

-- A walk on the twin reaches the town.
cy:send("walk 13 6 0 14")
local moved = ada:expect("mv")
assert_eq({ moved.id, moved.x, moved.y }, { cy.id, 13, 6 }, "Ada sees Cy walk")

-- Leaving the twin is an `out` in the town.
cy:leave()
assert_eq(ada:expect("out").id, cy.id, "Ada sees Cy go")
