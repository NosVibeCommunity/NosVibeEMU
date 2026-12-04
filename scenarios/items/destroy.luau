-- Destroying an item (docs/spec/items/inventory.md §3): `b_i` asks, the first Yes asks again, the second destroys
-- the whole stack; a No does nothing.
local p = quick_login("packer")

p:send("b_i 2 0")
local first = p:expect_next("dlg")
assert_eq({ first.words[1], first.words[2] }, { "#b_i^2^0^1", "#b_i^0^0^5" }, "Yes asks again, No does nothing")
p:send("b_i^0^0^5")
p:expect_none("dlg")
p:expect_none("ivn")

p:send("b_i^2^0^1")
local second = p:expect_next("dlg")
assert_eq({ second.words[1], second.words[2] }, { "#b_i^2^0^2", "#b_i^2^0^5" }, "the second question")
p:send("b_i^2^0^2")
assert_eq(p:expect_next("ivn").line, "ivn 2 0.0.0.0.0", "the 99 pebbles are gone")

p:send("b_i 2 0")
p:expect_none("dlg")
