-- Tattoos (D149, docs/spec/upgrades/tattoos.md): learned from a book (`up_gr 81`), upgraded (`82`), protected (`85`),
-- their pattern changed (`tchange`), removed with the remover (`82 2`). Outcomes forced; the audit is clean at the end.
local s = quick_login("smith")
s:received()
local function force(outcome)
    world.command("upgrade.force", { outcome = outcome, count = 1, player = "Smith" })
end

world.command("player.gold", { amount = "100000", player = "Smith" })
world.create_item("Smith", 900)
world.create_item("Smith", 1232, 40)
world.create_item("Smith", 1229, 1)
world.create_item("Smith", 1230, 1)
world.create_item("Smith", 1231, 2)
s:received()

-- The book's first skill, at level 0.
force("0")
s:send("up_gr 81 1 0")
-- The answer first, then what the change causes (the skill window): all held until the save is stored (D141).
assert(string.find(s:expect("say").message, "Applied the", 1, true))
s:expect("ski")
s:received()
force("success")
s:send("up_gr 82 1 700")
assert_eq(string.sub(s:expect("msg").line, 7), "Upgraded the Fern Mark tattoo! +1")
s:received()
force("downgrade")
s:send("up_gr 85 1 700")
assert_eq(string.sub(s:expect("msg").line, 7),
    "Major failure! However the Tattoo Safeguard Scroll prevented the level from dropping.")
s:received()
force("downgrade")
s:send("up_gr 82 1 700")
assert_eq(string.sub(s:expect("msg").line, 7), "Major failure! Level has been reduced by 1.")
s:received()
-- The pattern: to the design's other skill.
s:send("tchange 1 700 701")
-- The answer and the skill window it causes are held until the change is saved (D141): live, after the save.
s:expect("shop_end")
s:expect("ski")
s:received()
s:send("up_gr 82 2 701")
s:expect("modal")
s:received()
assert_eq(#s:items().tattoos, 0)
assert_eq(world.audit("Smith").clean, true)
