-- Movement lines that do not read are dropped without an answer, and the connection stays
-- (docs/spec/world/movement.md §2.1, §3, §4; portals.md §2): a walk without its fields or with a number out of
-- range, a broken rest, a turn past the last direction, a `preq` whose flag is neither 0 nor 1. A good walk after them
-- is the first thing either player gets (lines are handled in order).
local ada = quick_login("ada")
local bo = quick_login("bo")
ada:expect("in")

for _, line in { "walk", "walk 5", "walk -1 2 0 14", "walk 5 2 0 300", "rest 1 1", "dir 8 1 " .. ada.id, "preq 2" } do
    ada:send(line)
end
ada:send("walk 13 6 0 14")
assert_eq(ada:expect_next("cond").id, ada.id, "no answer before; the connection is still there")
assert_eq(bo:expect_next("mv").id, ada.id, "nothing shown before")
