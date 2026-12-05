-- Moving items (docs/spec/items/inventory.md §2): `mvi` moves all of an item to a free slot, splits part of a stack
-- off as a new item, fills an equal stack, swaps two items; `mve` moves a card or a costume between the equipment and
-- its own pocket. Each move answers the slot moved from, then the slot moved to (a swap the other way round).
local p = quick_login("packer")

local function moved(line, first, second, why)
    p:send(line)
    assert_eq({ p:expect_next("ivn").line, p:expect_next("ivn").line }, { first, second }, why)
end

moved("mvi 1 0 3 5", "ivn 1 0.1001.7.0", "ivn 1 5.1001.3.0", "three potions split off")
moved("mvi 1 5 3 1", "ivn 1 5.0.0.0.0", "ivn 1 1.1001.7.0", "and put on the other stack: the split one is gone")
moved("mvi 1 0 7 1", "ivn 1 0.0.0.0.0", "ivn 1 1.1001.14.0", "two stacks of the same make one")
moved("mvi 0 0 1 1", "ivn 0 1.1.0.0.0.0", "ivn 0 0.12.0.0.0.0", "the sword and the armour change places")
moved("mvi 0 1 1 9", "ivn 0 1.0.0.0.0", "ivn 0 9.1.0.0.0.0", "the sword to a free slot")
moved("mve 6 0 0 3", "ivn 6 0.0.0.0.0", "ivn 0 3.50.0.0.0.0", "the card to the equipment pocket")
moved("mve 0 3 6 2", "ivn 0 3.0.0.0.0", "ivn 6 2.50.0.0.0", "and back to its own")
moved("mve 0 2 7 0", "ivn 0 2.0.0.0.0", "ivn 7 0.60.0.0.0", "the costume to the costume pocket")

-- Refused, nothing answered: a slot beyond the pocket, more than the stack holds, a sword among the cards, a card
-- among the costumes.
for _, line in { "mvi 2 0 1 48", "mvi 2 0 100 1", "mve 0 9 6 0", "mve 6 2 7 1" } do
    p:send(line)
    p:expect_none("ivn")
end

-- Relogged, the pockets are as moved.
p:leave()
local again = login("packer")
again:send("mvi 1 1 1 2")
assert_eq(again:expect_next("ivn").line, "ivn 1 1.1001.13.0", "fourteen were saved")
