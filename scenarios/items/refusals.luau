-- Every refusal of the equip rules (docs/spec/items/equipment.md §1): the class, the level, the sex, the job level,
-- the hero level ("You can't wear this item." or "Your job level is too low!" in the chat, in yellow), what is not
-- worn and a partner's slot (nothing), a destroyed specialist card (in the middle of the screen). Nothing moves.
local p = quick_login("picky")

local function refused(line, text, why)
    p:send(line)
    local say = p:expect_next("say")
    assert_eq({ say.color, say.message }, { 10, text }, why)
    p:expect_none("ivn")
    p:expect_none("equip")
end

refused("wear 0 0", "You can't wear this item.", "an archer's bow on an adventurer")
refused("wear 1 0", "You can't wear this item.", "armour of level 50 at level 1")
refused("wear 2 0", "You can't wear this item.", "a mask for women on a man")
refused("wear 3 0", "Your job level is too low!", "job level 30 at job level 1")
refused("wear 4 0", "You can't wear this item.", "a heroic sword at hero level 0")

p:send("wear 5 0")
p:expect_none("say")
p:expect_none("ivn")
p:send("wear 0 1")
p:expect_none("say")
p:send("wear 30 0")
p:expect_none("say")

-- The destroyed card is moved to the equipment pocket first (`mve`), then refused.
p:send("mve 6 0 0 6")
assert_eq(p:expect_next("ivn").line, "ivn 6 0.0.0.0.0", "out of the specialist pocket")
assert_eq(p:expect_next("ivn").line, "ivn 0 6.50.-2.0.0.0", "into the equipment pocket")
p:send("wear 6 0")
assert_eq(p:expect_next("msg").line, "msg 0 You can't wear destroyed Specialist Card.", "in the middle of the screen")
p:expect_none("equip")
