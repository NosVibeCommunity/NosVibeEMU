-- An item that binds when worn asks first (docs/spec/items/equipment.md §1, rule 9): a timed costume answers `qna`
-- whose Yes sends `wear <slot> 0 1` back; the answer wears and binds it. Taken off and worn again, bound, it asks
-- nothing; the answer sent again for a bound item is ignored.
local w = quick_login("wardrobe")

w:send("wear 6 0")
local qna = w:expect_next("qna")
assert_eq(qna.words[1], "#wear^6^0^1", "Yes wears it with the bind mark")
w:expect_none("equip")

w:send("wear^6^0^1")
assert_eq(w:expect_next("ivn").line, "ivn 0 6.0.0.0.0", "the pocket slot is emptied")
assert_eq(w:expect_next("equip").line, "equip 0 0 13.60.0.0.0.0", "worn as the costume")
w:expect_next("eq")
-- The rebuild cuts the stored MP to its maximum, first shown here (PR #12, P1).
assert_eq(w:expect_next("stat").line, "stat 221 410 155 155 0 66816", "the MP cut to its maximum")

w:send("remove 13 0")
assert_eq(w:expect_next("equip").line, "equip 0 0", "taken off")
assert_eq(w:expect_next("ivn").line, "ivn 0 6.60.0.0.0.0", "back to the first free slot")
w:expect_next("eq")

w:send("wear^6^0^1")
w:expect_none("equip")
w:send("wear 6 0")
w:expect_none("qna")
assert_eq(w:expect_next("ivn").line, "ivn 0 6.0.0.0.0", "bound already: worn without a question")
