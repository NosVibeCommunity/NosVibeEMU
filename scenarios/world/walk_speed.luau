-- A walk announcing another speed than the player's is corrected and checked at the player's own
-- (docs/spec/world/movement.md §2.2 step 1): the walker gets its `cond` at its speed first, then the walk's answer;
-- the others see the walk at the player's speed. A walk the claimed speed would allow but the player's does not
-- is refused.
local ada = quick_login("ada", { map = 3, x = 1, y = 2 })
local bo = quick_login("bo", { map = 3, x = 30, y = 3 })
ada:expect("in")
bo:expect("in")

ada:send("walk 11 2 0 30")
local answers = ada:received()
assert_eq(#answers, 2, "two answers")
for _, cond in answers do
    assert_eq({ cond.header, cond.speed }, { "cond", 14 }, "a cond at the player's speed")
end
assert_eq(bo:expect("mv").speed, 14, "Bo sees the walk at Ada's speed")

-- 11 cells: within 30 × 0.4 + 5, not within Ada's 10.6.
ada:send("walk 22 2 0 30")
ada:expect("cond")
ada:expect("cond")
assert_eq(ada:expect("tp").x, 11, "refused at Ada's speed")
