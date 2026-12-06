-- A periodic effect and a state (docs/spec/combat/buffs.md §3): card 3 bleeds 3 HP at once and every 2 s
-- (`interval × 2` seconds) through combat's damage path (`stat` each time) until it ends after 10 s; card 5 holds the
-- player for 3 s: `cond` shows it cannot move, a walk is put back (`tp`), and `cond` again when it ends.
local function wait(ms)
    for _ = 1, ms // 100 do
        time.advance(100)
    end
end
local b = quick_login("brawler")
b:received()

world.command("buff.apply", { card = 3, player = "Brawler" })
assert_eq(b:expect("bf").line, "bf 1 " .. b.id .. " 0.3.100 1", "10 s")
wait(100)
assert_eq(world.player("Brawler").hp, 218, "3 HP at once")
wait(2000)
assert_eq(world.player("Brawler").hp, 215, "and 2 s later")
wait(8000)
assert_eq(b:expect("bf").line, "bf 1 " .. b.id .. " 0.3.0 1", "it ran out")
assert_eq(world.player("Brawler").hp, 206, "five ticks of 3")

world.command("buff.apply", { card = 5, player = "Brawler" })
local held = b:expect("cond")
assert_eq({ held.words[3], held.words[4] }, { "0", "1" }, "cannot move")
b:send("walk 3 18 0 " .. held.words[5])
assert_eq(b:expect("tp").line, "tp 1 " .. b.id .. " 2 18 0", "put back")
wait(3100)
local free = b:expect("cond")
assert_eq({ free.words[3], free.words[4] }, { "0", "0" }, "free again")
