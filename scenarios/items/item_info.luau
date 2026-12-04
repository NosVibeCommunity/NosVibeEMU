-- The item information window (docs/spec/items/packets.md §3): `eqinfo` answers the `e_info` form of the item, with
-- its definition's numbers, its rarity's bonus, upgrade, shell, carved runes and cellons.
local g = quick_login("geared")

-- The sword (main weapon, worn): 14-23 damage, hit 17, crit 3 % / 60 %, price 55; +13, rarity 7; an S shell of
-- two lines (option 1: 180, option 2: 30); carved runes at level 2 with rune 1 (BCard 3, its first sub-type: `3.0`,
-- the client counts sub-types from 0) at its first tier (7 × 4).
g:send("eqinfo 0 0")
assert_eq(
    g:expect_next("e_info").line,
    "e_info 0 1 7 13 0 1 14 23 17 3 60 0 0 55 -1 0 0 2 0 4.1.180 4.2.30 2 0 1 3.0.28.0.1 0",
    "the weapon form"
)
-- The bow (secondary weapon of adventurers and archers, worn): damaged (-2), no lines.
g:send("eqinfo 0 5")
assert_eq(g:expect_next("e_info").line, "e_info 0 8 -2 0 0 1 10 14 15 0 0 0 0 60 -1 0 0 0 0 0 0 0 0", "no lines")
-- The armour (worn, +5) and the spare one (pocket slot 3).
g:send("eqinfo 0 1")
assert_eq(g:expect_next("e_info").line, "e_info 2 12 0 5 0 0 12 10 8 6 80 -1 0 0 0 0 0 0 0 0", "the armour form")
g:send("eqinfo 1 3")
assert_eq(g:expect_next("e_info").line, "e_info 2 12 0 0 0 0 12 10 8 6 80 -1 0 0 0 0 0 0 0 0", "from the pocket")
-- The ring (worn): level 10, 2 cellon slots up to level 3, one line (option 0: 400).
g:send("eqinfo 0 7")
assert_eq(g:expect_next("e_info").line, "e_info 4 30 10 3 2 1 0 0 3 400", "the jewel form")
-- An empty place and the information windows of later phases answer nothing.
for _, line in { "eqinfo 0 9", "eqinfo 1 30", "eqinfo 2 1", "eqinfo 5 0" } do
    g:send(line)
    g:expect_none("e_info")
end

-- The wardrobe's costume, fairy, amulet, gloves and card forms.
local w = quick_login("wardrobe")
local forms = {
    { "eqinfo 1 6", "e_info 2 60 0 0 0 0 0 0 0 0 500 -1 1 720 0", "a costume suit: 720 hours" },
    { "eqinfo 1 7", "e_info 3 61 0 0 0 0 0 1 1 1 1 0 -1 1 0 0", "a costume hat" },
    { "eqinfo 1 5", "e_info 4 40 1 30 0 0 0 1 0 0 0 0 0 0", "a fairy: fire, 30 %, may be traded" },
    { "eqinfo 1 11", "e_info 4 69 0 3 0 0 0", "an amulet: three uses" },
    { "eqinfo 1 8", "e_info 3 62 0 3 3 3 0 5 0 0 2 40 0 0 -1", "gloves" },
    { "eqinfo 1 10", "e_info 4 68 0 5 3 0 300", "a necklace without cellons" },
}
for _, case in forms do
    w:send(case[1])
    assert_eq(w:expect_next("e_info").line, case[2], case[3])
end
