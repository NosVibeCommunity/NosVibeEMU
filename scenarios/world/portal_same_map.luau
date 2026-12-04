-- A portal to a cell of its own map moves the player at once, for the whole map to see (`tp`), without a map change
-- (docs/spec/world/portals.md §2.2): the corridor's portal 7 on (38, 2) leads to (5, 2). Not being a map change, it
-- does not start the portal cooldown again: three cells west, portal 5 (1, 2) to the town is taken at once.
local ada = quick_login("ada", { map = 3, x = 37, y = 2 })
local bo = quick_login("bo", { map = 3, x = 10, y = 3 })
ada:expect("in")
bo:expect("in")
time.advance(2000)

ada:send("preq")
for _, client in { ada, bo } do
    local tp = client:expect("tp")
    assert_eq({ tp.id, tp.x, tp.y }, { ada.id, 5, 2 }, client.name)
end
ada:expect_none("c_map")
bo:expect_none("out")

ada:send("walk 2 2 0 14")
ada:expect("cond")
ada:send("preq")
ada:expect_none("say")
assert_eq(ada:expect("at").map, 1, "in the town at once")
