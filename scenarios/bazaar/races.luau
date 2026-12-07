-- Concurrency across channels (D156, D167): the realm takes requests in arrival order and locks a listing while an
-- operation on it is unsaved. Two buyers on two channels at once: the first wins, the second is refused at once. A
-- claim and a buy at once: the first wins. A buy whose save fails keeps its lock (another buyer is refused) until the
-- retry stores it. Both audits stay clean.
setup({ channels = 2 })
local ada = quick_login("ada", { map = 7, x = 9, y = 3 })
local cy = quick_login("cy", { map = 7, x = 9, y = 3 })
local bo = quick_login("bo", { map = 7, x = 9, y = 3, channel = 2 })
for _, name in ipairs({ "Ada", "Bo", "Cy" }) do
    world.command("player.gold", { amount = "10000", player = name })
end
world.create_item("Ada", 1, 1, 0, 0)
world.create_item("Ada", 1200, 9)
time.advance(60000)
for _, client in ipairs({ ada, bo, cy }) do
    client:received()
    client:send("n_run 60 0 2 3")
    client:expect("wopen")
end

-- A sword, alone.
ada:send("c_reg 0 0 0 0 0 1 0 1 1000 500 0")
assert_eq(ada:expect("rc_reg").line, "rc_reg 1")
ada:send("c_slist 0 0")
local sword = string.match(ada:expect("rc_slist").line, "^rc_slist 0  0 (%d+)|")

-- Cy (channel 1) and Bo (channel 2) buy it in the same round: channel 1's shard is first.
cy:send("c_buy " .. sword .. " 1 1 1000")
bo:send("c_buy " .. sword .. " 1 1 1000")
assert_eq(cy:expect("rc_buy").line, "rc_buy 1 1 Ada 1 1000 0 0 0")
assert_eq(bo:expect("rc_buy").line, "rc_buy 0 0  0 0 0 0 0")
assert_eq(bo:expect_next("info").line, "info The offer has been updated. The purchase has been aborted.")
bo:expect_none("ivn")
assert_eq(world.audit_realm().clean, true)

-- A stack: Ada claims while Bo buys, in the same round: the claim is first, the buy refused.
time.advance(1000)
ada:send("c_reg 0 2 0 0 0 1 0 9 10 500 0")
assert_eq(ada:expect("rc_reg").line, "rc_reg 1")
time.advance(3000)
ada:send("c_slist 0 1")
local stack = string.match(ada:expect("rc_slist").line, "^rc_slist 0  0 (%d+)|")
time.advance(1000)
ada:send("c_scalc " .. stack .. " 1200 9 9 10")
bo:send("c_buy " .. stack .. " 1200 1 10")
assert_eq(ada:expect("rc_scalc").line, "rc_scalc 1 10 0 9 0 0 1200")
assert_eq(bo:expect("rc_buy").line, "rc_buy 0 0  0 0 0 0 0")
assert_eq(world.audit("Ada").clean, true)

-- Listed again; Bo's buy fails to save: he is told once, the listing stays locked (Cy is refused), the retry stores it.
time.advance(1000)
ada:send("c_reg 0 2 0 0 0 1 0 9 10 500 0")
assert_eq(ada:expect("rc_reg").line, "rc_reg 1")
time.advance(3000)
ada:send("c_slist 0 1")
stack = string.match(ada:expect("rc_slist").line, "^rc_slist 0  0 (%d+)|")
world.fail_saves(1)
time.advance(1000)
bo:send("c_buy " .. stack .. " 1200 3 10")
assert_eq(bo:expect("say").message, "Saving is delayed; the result shows once it is stored.")
bo:expect_none("rc_buy")
time.advance(1000)
cy:send("c_buy " .. stack .. " 1200 1 10")
assert_eq(cy:expect("rc_buy").line, "rc_buy 0 0  0 0 0 0 0")
assert_eq(world.audit_realm().clean, true, "nothing of the failed save is stored")
time.advance(10000)
assert_eq(bo:expect("rc_buy").line, "rc_buy 1 1200 Ada 3 10 0 0 0")
assert_eq(ada:expect("say").message, "Your item 3x River Pebble has been sold in NosBazaar.")

-- Claimed: the six unsold back, 30 less 1 (5 %, rounded down), and the sword's 1,000 less 50.
time.advance(1000)
ada:send("c_scalc " .. stack .. " 1200 6 9 10")
assert_eq(ada:expect("rc_scalc").line, "rc_scalc 1 10 3 9 1 29 1200")
time.advance(1000)
ada:send("c_scalc " .. sword .. " 1 0 1 1000")
assert_eq(ada:expect("rc_scalc").line, "rc_scalc 1 1000 1 1 50 950 1")
for _, name in ipairs({ "Ada", "Bo", "Cy" }) do
    assert_eq(world.audit(name).clean, true, name)
end
assert_eq(world.audit_realm().clean, true)
