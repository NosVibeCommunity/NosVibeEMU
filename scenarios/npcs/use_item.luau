-- Using items (D134; docs/spec/items/use.md): a recovery potion heals and is spent, the next waits 500 ms, one at
-- full HP and MP is kept; a card the player cannot wear is refused from its pocket; an item without a use does
-- nothing.
local packer = quick_login("packer")
packer:received()
local use = function(pocket, slot)
    packer:send(string.format("u_i 1 %d %d %d", packer.id, pocket, slot))
end

-- Full HP and MP: the potion is kept.
use(1, 0)
packer:expect_none("ivn")

-- Dead, then revived in the town at half HP and MP.
world.command("player.kill", { player = "Packer" })
time.advance(3000)
packer:received()

use(1, 0)
assert_eq(packer:expect("ivn").line, "ivn 1 0.1001.9.0", "one of ten spent")
packer:expect("stat")
use(1, 0)
packer:expect_none("ivn")
time.advance(500)
use(1, 0)
assert_eq(packer:expect("ivn").line, "ivn 1 0.1001.8.0", "after the wait")

-- The specialist card of the specialist pocket: a level-1 adventurer cannot wear it.
use(6, 0)
assert_eq(packer:expect("say").message, "You can't wear this item.")

-- A material: no use.
use(2, 0)
packer:expect_none("ivn")
assert_eq(world.audit("Packer").clean, true)

-- A full potion fills HP and MP, one restoring nothing is kept (council P7A N8); a specialist point item adds its
-- points; a costume is worn from the costume pocket (N15).
local quaffer = quick_login("quaffer")
quaffer:received()
local drink = function(pocket, slot)
    quaffer:send(string.format("u_i 1 %d %d %d", quaffer.id, pocket, slot))
end
world.command("player.kill", { player = "Quaffer" })
time.advance(3000)
quaffer:received()

drink(1, 1)
assert_eq(quaffer:expect("say").message, "You can't use this item.")
quaffer:expect_none("ivn")
drink(1, 0)
assert_eq(quaffer:expect("ivn").line, "ivn 1 0.1246.1.0", "one full potion spent")
local stat = quaffer:expect("stat").line
local hp, hp_max, mp, mp_max = stat:match("^stat (%d+) (%d+) (%d+) (%d+)")
assert_eq(hp, hp_max, "full HP")
assert_eq(mp, mp_max, "full MP")

drink(1, 2)
quaffer:expect("sp")
assert_eq(quaffer:expect("ivn").line, "ivn 1 2.1248.2.0", "one point item spent")

drink(7, 0)
quaffer:expect("eq")
assert_eq(world.audit("Quaffer").clean, true)
