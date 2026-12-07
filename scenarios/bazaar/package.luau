-- A package (`c_reg`'s package flag, docs/spec/bazaar/bazaar.md §5; review R1-1): Ada lists four of her stones as one
-- package; Bo finds it marked as a package, is refused when he buys two of the four (the offer was updated), and buys
-- all four. Ada claims the gold, less the 5 % sale fee. Both audits stay clean.
local ada = quick_login("ada", { map = 7, x = 9, y = 3 })
local bo = quick_login("bo", { map = 7, x = 9, y = 3 })
ada:received()
bo:received()
world.command("player.gold", { amount = "10000", player = "Ada" })
world.command("player.gold", { amount = "10000", player = "Bo" })
world.create_item("Ada", 1200, 10)
ada:received()
bo:received()
time.advance(60000)
ada:send("n_run 60 0 2 3")
ada:expect("wopen")
bo:send("n_run 60 0 2 3")
bo:expect("wopen")

ada:send("c_reg 0 2 0 0 0 1 1 4 100 500 0")
assert_eq(ada:expect("rc_reg").line, "rc_reg 1")
bo:send("c_blist 0 0 0 0 0 0 0 0 0")
local found = bo:expect("rc_blist").line
local package = string.match(found, "^rc_blist 0 (%d+)|")
assert(package and string.find(found, "|Ada|1200|4|1|100|", 1, true), found)
ada:send("c_slist 0 0")
local mine = ada:expect("rc_slist").line
assert(string.find(mine, "|1200|0|4|1|100|1|", 1, true), mine)

bo:send("c_buy " .. package .. " 1200 2 100")
assert_eq(bo:expect("rc_buy").line, "rc_buy 0 0  0 0 0 0 0", "a package is not bought in part")
assert_eq(bo:expect_next("info").line, "info The offer has been updated. The purchase has been aborted.")
time.advance(1000)
bo:send("c_buy " .. package .. " 1200 4 100")
assert_eq(bo:expect("rc_buy").line, "rc_buy 1 1200 Ada 4 100 0 0 0", "bought whole")
ada:expect("say")

ada:send("c_scalc " .. package .. " 1200 0 4 100")
assert_eq(ada:expect("rc_scalc").line, "rc_scalc 1 100 4 4 20 380 1200")
assert_eq(world.audit("Ada").clean, true)
assert_eq(world.audit("Bo").clean, true)
assert_eq(world.audit_realm().clean, true)
