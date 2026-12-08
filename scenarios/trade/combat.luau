-- The combat lockout (docs/spec/trade/exchange.md §2): a player who hit something or was hit in the last 10 s neither
-- asks for a trade nor is asked; the other side is told by name. 10 s later, it may.
local b = quick_login("brawler")
local bo = quick_login("bo", { map = 2, x = 3, y = 18 })
b:send("$skill 200")
local foe = world.command("monster.spawn", { vnum = 1, moves = "no", player = "Brawler" }).monsters[1].id
b:received()
bo:received()
b:send("u_s 0 3 " .. foe)
b:read_until("su")
world.command("monster.kill", { radius = 5, player = "Brawler" })
b:received()
bo:received()

b:send("req_exc 1 " .. bo.id)
assert_eq(b:expect("info").line, "info You can't trade during combat.")
bo:expect_none("dlg")
bo:send("req_exc 1 " .. b.id)
assert_eq(bo:expect("info").line, "info Player Brawler is in battle.")
b:expect_none("dlg")

time.advance(10000)
b:received()
bo:received()
bo:send("req_exc 1 " .. b.id)
assert_eq(b:expect("dlg").line, string.format(
    "dlg #req_exc^2^%d #req_exc^5^%d Player Bo [81(+0)Lv.] wants to trade with you.", bo.id, bo.id))
