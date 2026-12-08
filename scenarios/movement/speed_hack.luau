-- A speed hack: short walks in a row, each within the tolerance of the last, sent faster than the speed allows
-- (docs/spec/world/movement.md §2.7). Ada (speed 14) walks two cells back and forth every 50 ms; each walk lasts
-- 357 ms, charged 297, so she owes 247 ms more at each, and the budget's allowance (4784 ms) runs out at the
-- twentieth: refused with `cond` and a `tp` back. Standing still pays the debt back.
local ada = quick_login("ada", { map = 3, x = 3, y = 2 })

local x = 3
for k = 1, 19 do
    local to = if x == 3 then 5 else 3
    ada:send(`walk {to} 2 0 14`)
    ada:expect("cond")
    ada:expect_none("tp")
    x = to
    time.advance(50)
end

local to = if x == 3 then 5 else 3
ada:send(`walk {to} 2 0 14`)
ada:expect("cond")
assert_eq(ada:expect("tp").x, x, "the twentieth walk in a second is refused")
assert_eq(world.player("Ada").x, x, "she stays where the last accepted walk left her")

time.advance(5000)
ada:send(`walk {to} 2 0 14`)
ada:expect("cond")
ada:expect_none("tp")
assert_eq(world.player("Ada").x, to, "five seconds later, accepted")
