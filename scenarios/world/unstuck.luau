-- `$unstuck` (`player.unstuck`, docs/spec/toolkit/commands.md §7; the reference server's `unstuck`; owner question 5):
-- a player loads its map again where it stands, 30 s after its last map change (an unstuck is one), never while
-- trading.
local ada = quick_login("ada")
local bo = quick_login("bo")
ada:received()
bo:received()

ada:send("$unstuck")
local early = ada:expect("say")
assert_eq({ early.color, early.message }, { 11, "unstuck: wait 30 seconds after a map change" }, "too soon after entering")

time.advance(30000)
ada:received()
ada:send("$unstuck")
local at = find(ada:expect_join(), "at")
assert_eq({ at.map, at.x, at.y }, { 1, 12, 6 }, "the same map and cell again")
local done = ada:expect("say")
assert_eq({ done.color, done.message }, { 12, "Map reloaded." })
ada:send("$unstuck")
assert_eq(ada:expect("say").color, 11, "and the wait starts again")

time.advance(30000)
ada:received()
bo:received()
ada:send("req_exc 1 " .. bo.id)
bo:expect("dlg")
bo:send("req_exc^2^" .. ada.id)
ada:expect("gbex")
ada:send("$unstuck")
assert_eq(ada:expect("say").message, "unstuck: not while trading")
ada:expect_none("at")
