-- A running buff keeps the card it landed with (plan D51, docs/spec/combat/buffs.md §1): a new card 1007 (attack +10)
-- lands, the content then makes it +30; the running one keeps +10 until it lands again, then +30.
local b = quick_login("brawler")
b:received()
local function attack()
    return b:stats("attack.flat.all").stats[1].total
end
local before = attack()
local function card(value)
    return "[[card]]\nid = 1007\nname = 1\nlevel = 1\ngroup = 7\nduration = 600\n"
        .. "effects = [{ bcard = \"3.1\", first = " .. value .. " }]\n"
end
assert_eq(content.edit({ ["cards/01.toml"] = card(10) }).result, "applied", "card 1007 added")
assert_eq(world.command("buff.apply", { card = 1007, player = "Brawler" }).landing, "landed", "card 1007 lands")
assert_eq(attack(), before + 10, "+10")
assert_eq(content.edit({ ["cards/01.toml"] = card(30) }).result, "applied", "card 1007 made +30")
assert_eq(attack(), before + 10, "the running one keeps +10")
assert_eq(world.command("buff.apply", { card = 1007, player = "Brawler" }).landing, "renewed", "lands again")
assert_eq(attack(), before + 30, "now +30")
