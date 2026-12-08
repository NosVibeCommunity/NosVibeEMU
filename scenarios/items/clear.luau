-- `item.clear` (`$clearinv`; docs/spec/items/commands.md §8): an administrator destroys a pocket's items, or all and
-- what is worn; each a `destroyed` item event (the audit stays clean); the emptied slots' `ivn`, `equip` for the worn.
-- A game master may not.
local r = quick_login("root")
local s = quick_login("smith")
r:received()
world.create_item("Root", 1)
world.create_item("Root", 1002, 4)
world.create_item("Root", 40)
r:received()
r:send("wear 1 0")
r:expect("equip")
r:received()

-- The etc pocket only.
local answer = world.command("item.clear", { pocket = "etc", worn = "no", player = "Root" })
assert_eq(answer.items, 1, "the potions")
assert_eq(r:expect("ivn").line, "ivn 2 0.0.0.0.0", "the etc slot emptied")

-- All, worn too, from the `$` line.
r:send("$clearinv")
assert_eq(r:expect("ivn").line, "ivn 0 0.0.0.0.0", "the sword's slot emptied")
r:expect("equip")
assert_eq(r:expect("say").color, 12)
assert_eq(#r:items().items, 0, "nothing left")
assert_eq(world.audit("Root").clean, true, "the audit is clean")

-- A game master: nothing.
s:received()
s:send("$clearinv")
s:expect_none("say")
