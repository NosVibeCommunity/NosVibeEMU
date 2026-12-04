-- Within a second of sitting down or standing up, a walk is measured from where the client is expected along its
-- last walk, not from that walk's target (docs/spec/world/movement.md §2.3). Ada walks 10 cells (1785 ms at speed
-- 14), sits and stands 300 ms in; 100 ms later she is expected near (3, 2), and 10 more cells from (11, 2) are 18
-- from there: refused. Once the second after the rest is over, the same walk is measured from (11, 2): accepted.
local ada = quick_login("ada", { map = 3, x = 1, y = 2 })
ada:expect("at")

ada:send("walk 11 2 0 14")
ada:expect("cond")
time.advance(300)
ada:send("rest 1 1 " .. ada.id)
ada:send("rest 1 1 " .. ada.id)
assert_eq(ada:expect("rest").sitting, true, "sat down")
assert_eq(ada:expect("rest").sitting, false, "stood up")

time.advance(100)
ada:send("walk 21 2 0 14")
ada:expect("cond")
assert_eq(ada:expect("tp").x, 11, "refused: measured from the expected cell")

time.advance(1000)
ada:send("walk 21 2 0 14")
ada:expect("cond")
ada:expect_none("tp")
assert_eq(world.player("Ada").x, 21, "accepted: measured from the target")
