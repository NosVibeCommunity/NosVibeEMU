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
