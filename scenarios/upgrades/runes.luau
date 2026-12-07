-- Rune carving (D149, docs/spec/upgrades/runes.md): `up_gr 83` carves a rune (`ru_suc`), a fortune scroll (`86`)
-- protects from ruin, a ruin is repaired by the anvil, the solvent takes the newest level off once, the hammer removes
-- the runes. Outcomes forced; the audit is clean at the end.
local s = quick_login("smith")
s:received()
local function force(outcome)
    world.command("upgrade.force", { outcome = outcome, count = 1, player = "Smith" })
end
local function use_on(pocket, slot, target)
    s:send(string.format("u_i 1 %d %d %d 0 0 0 %d", s.id, pocket, slot, target))
end

world.command("player.gold", { amount = "100000", player = "Smith" })
world.create_item("Smith", 1)
world.create_item("Smith", 1225, 40)
world.create_item("Smith", 1219, 2)
world.create_item("Smith", 1222, 1)
world.create_item("Smith", 1223, 1)
world.create_item("Smith", 1224, 1)
s:received()

-- A success: rune 1 at tier 1.
force("success")
force("0")
s:send("up_gr 83 1 0 0")
assert_eq(s:expect("ru_suc").line, "ru_suc 0 3.0.28.0.1 2448 1 1")
s:received()
-- The fortune scroll opens its window; a protected ruin keeps the item.
s:send(string.format("u_i 1 %d 1 0", s.id))
assert_eq(s:expect("guri").line, string.format("guri 12 1 %d 93 0", s.id))
force("ruin")
s:send("up_gr 86 1 0 0")
assert_eq(string.sub(s:expect("msg").line, 7), "The rune upgrade failed, but the scroll kept the equipment from being damaged.")
s:received()
-- Unprotected: ruined, refused until the anvil.
force("ruin")
s:send("up_gr 83 1 0 0")
assert_eq(string.sub(s:expect("msg").line, 7),
    "The rune upgrade failed and the equipment has been damaged. Damaged equipment can't be upgraded.")
s:received()
s:send("up_gr 83 1 0 0")
assert_eq(s:expect("say").message, "The equipment is damaged. Repair it with a Rune Repair Anvil first.")
use_on(1, 1, 0)
assert_eq(s:expect("say").message, "The damaged equipment has been repaired.")
s:received()
-- Carved to +2, the solvent takes it back to +1, once.
force("success")
force("0")
s:send("up_gr 83 1 0 0")
s:expect("ru_suc")
s:received()
use_on(1, 3, 0)
s:expect("ivn")
s:received()
-- The hammer.
use_on(1, 2, 0)
assert_eq(s:expect("say").message, "The runes have been removed.")
assert_eq(world.audit("Smith").clean, true)
