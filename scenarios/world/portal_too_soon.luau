-- A portal is refused within 2 s of the player's last map change (entering the world is one), and that refusal
-- alone is answered: the official line, in yellow (colour 10), to the taker only (docs/spec/world/portals.md §2.1).
local ada = quick_login("ada", { x = 21, y = 6, map = 1 })
local bo = quick_login("bo")
bo:expect("in")
ada:received()

ada:send("preq")
local said = ada:expect("say")
assert_eq({ said.id, said.color, said.message }, { ada.id, 10, "You will be able to move shortly." })
ada:expect_none("c_map")
bo:expect_none("say")

time.advance(2000)
ada:send("preq")
assert_eq(ada:expect("c_map").entering, false, "taken once the 2 s are over")
