-- Wearing an item of each worn slot kind (docs/spec/items/equipment.md §2): the pocket slot is emptied (`ivn`), the
-- equipment window redrawn (`equip`) and the new look shown (`eq`; `pairy` for the fairy). Timed costumes, the weapon
-- skin and the mini-pet ask first (scenarios/items/bind_dialog); here they are answered at once. After the look, the
-- stats system sends the character window (`sc`, `stat`, `cond`) when the item changed it: `expect` passes over it.
local w = quick_login("wardrobe")

-- Equipment pocket slot -> the worn slot its item goes to.
local plain = {
    { 0, 0 }, -- sword: main weapon
    { 1, 5 }, -- bow: secondary weapon
    { 2, 1 }, -- armour
    { 3, 2 }, -- hat
    { 4, 7 }, -- ring
    { 7, 14 }, -- costume hat (does not expire: no question)
    { 8, 3 }, -- gloves (no class)
    { 9, 4 }, -- boots (no class)
    { 11, 11 }, -- amulet
    { 13, 16 }, -- wings
    { 15, 8 }, -- bracelet
    { 16, 9 }, -- mask (for women)
}
for _, case in plain do
    local slot, worn = case[1], case[2]
    w:send("wear " .. slot .. " 0")
    assert_eq(w:expect("ivn").line, "ivn 0 " .. slot .. ".0.0.0.0", "the pocket slot " .. slot .. " is emptied")
    local equip = w:expect_next("equip")
    assert_eq(string.find(equip.line, " " .. worn .. "%.") ~= nil, true, "worn in slot " .. worn .. ": " .. equip.line)
    w:expect_next("eq")
end

-- The fairy and the timed necklace bind without a question; the fairy is shown to the map with `pairy`.
w:send("wear 5 0")
w:expect("ivn")
w:expect_next("equip")
w:expect_next("eq")
assert_eq(w:expect_next("pairy").line, "pairy 1 " .. w.id .. " 4 1 30 0", "a fire fairy of 30 %")
w:send("wear 10 0")
w:expect("ivn")
w:expect_next("equip")
w:expect_next("eq")

-- Those that ask: the answer puts them on.
for _, slot in { 6, 12, 14 } do
    w:send("wear " .. slot .. " 0")
    w:expect("qna")
    w:send("wear^" .. slot .. "^0^1")
    w:expect_next("ivn")
    w:expect_next("equip")
    w:expect_next("eq")
end

-- Everything is worn: the pocket keeps only the spare armour, and the look shows each drawn slot.
w:expect_none("ivn")
w:send("wear 17 0")
assert_eq(w:expect("equip").line:sub(1, 11), "equip 0 53 ", "the spare armour +5 of rarity 3 swapped in")
assert_eq(w:expect_next("ivn").line, "ivn 0 17.12.0.0.0.0", "the armour taken off in its place")
local eq = w:expect_next("eq")
assert_eq({ eq.worn, eq.main_weapon, eq.armor }, { "20.12.1.8.64.40.60.61.72.71.70", "00", "53" }, "the whole look")
