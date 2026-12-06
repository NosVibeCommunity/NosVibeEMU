-- The hit trace (docs/spec/combat/trace.md): `$trace on` adds a chat line per hit; `$trace <hit>` answers its full
-- breakdown; `combat.explain` runs a hit on the live world as JSON without changing it.
local b = quick_login("brawler")
b:send("$skill 200")
local foe = world.command("monster.spawn", { vnum = 1, moves = "no", player = "Brawler" }).monsters[1].id
b:send("$trace on")
b:received()
b:send("u_s 0 3 " .. foe)
local line
for _, packet in b:read_until("say") do
    if packet.header == "say" then
        line = packet.message
    end
end
local names = "Brawler -> #1(" .. foe .. ")"
assert_eq(string.sub(line, 1, #names + 3), "#0 " .. names, "the short line")
local breakdown = world.command("combat.trace", { mode = "0", player = "Brawler" })
assert_eq(string.sub(breakdown[1], 1, #names + 1), names .. ":", "the breakdown's first line")
local explained = world.command("combat.explain", { attacker = "Brawler", target = tostring(foe), skill = 200 })
assert_eq(explained.schema, 1, "versioned")
assert_eq(explained.landing, "normal", "the expected hit lands without a crit")
assert_eq(#explained.stages > 0, true, "its stages")
b:send("$trace off")
world.command("monster.kill", { radius = 5, player = "Brawler" })
