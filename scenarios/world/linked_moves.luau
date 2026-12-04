-- The town (map 1) and its twin (map 5) are linked (docs/spec/world/visibility.md §1): a move in the town is seen
-- on the twin as on the town's own map: a walk, a refused walk's `tp`, sitting, turning; and the twin's back.
local ada = quick_login("ada")
local cy = quick_login("cy", { map = 5, x = 12, y = 6 })
ada:expect("cl")

ada:send("walk 10 6 0 14")
ada:expect("cond")
local mv = cy:expect("mv")
assert_eq({ mv.id, mv.x, mv.y }, { ada.id, 10, 6 }, "Cy sees Ada walk")
ada:send("walk 50 6 0 14")
ada:expect("tp")
assert_eq(cy:expect("tp").x, 10, "and put back")
ada:send("rest 1 1 " .. ada.id)
ada:expect("rest")
assert_eq(cy:expect("rest").id, ada.id, "and sit")
ada:send("dir 3 1 " .. ada.id)
ada:expect("dir")
assert_eq(cy:expect("dir").direction, 3, "and turn")

cy:send("rest 1 1 " .. cy.id)
assert_eq(ada:expect("rest").id, cy.id, "Ada sees Cy sit")
