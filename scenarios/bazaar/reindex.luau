-- Search keys across a content reload (docs/spec/bazaar/bazaar.md §4, review R1-10): Ada lists a material (category
-- 10, ingredients); an operator's reload makes it an upgrade material (category 9), and Bo, on the other channel,
-- finds the live listing under its new category only, at once. Ada claims it back and destroys it; the reload is
-- undone.
setup({ channels = 2 })
local ada = quick_login("ada", { map = 7, x = 9, y = 3 })
local bo = quick_login("bo", { map = 7, x = 9, y = 3, channel = 2 })
ada:received()
bo:received()
world.command("player.gold", { amount = "10000", player = "Ada" })
ada:expect("gold")
local function ore(kind)
    return string.format('[[item]]\nid = 8080\nname = 12\npocket = "etc"\nkind = "%s"\nprice = 10\n', kind)
end
assert_eq(content.edit({ ["items/08.toml"] = ore("material") }).result, "applied", "a material added")
world.create_item("Ada", 8080, 1)
assert_eq(ada:expect("ivn").line, "ivn 2 0.8080.1.0")
time.advance(60000)

ada:send("n_run 60 0 2 3")
ada:expect("wopen")
ada:send("c_reg 0 2 0 0 0 1 0 1 100 500 0")
assert_eq(ada:expect("rc_reg").line, "rc_reg 1")

local function search(category)
    time.advance(1000)
    bo:send("c_blist 0 " .. category .. " 0 0 0 0 0 0 0")
    return bo:expect("rc_blist").line
end
bo:send("n_run 60 0 2 3")
bo:expect("wopen")
local found = search(10)
local listing = string.match(found, "^rc_blist 0 (%d+)|")
assert(listing and string.find(found, "|Ada|8080|1|0|100|", 1, true), found)
assert_eq(search(9), "rc_blist 0", "not an upgrade material yet")

-- The reload: the item is an upgrade material now; the live listing moves with it.
assert_eq(content.edit({ ["items/08.toml"] = ore("upgrade") }).result, "applied", "the kind changed")
assert_eq(search(10), "rc_blist 0", "no longer under ingredients")
assert(string.find(search(9), "^rc_blist 0 " .. listing .. "|"), "found under its new category")

-- Claimed back and destroyed, so the reload can be undone.
time.advance(1000)
ada:send("c_scalc " .. listing .. " 8080 1 1 100")
assert_eq(ada:expect("rc_scalc").line, "rc_scalc 1 100 0 1 0 0 8080")
ada:expect("ivn")
ada:send("b_i 2 0")
ada:expect("dlg")
ada:send("b_i^2^0^1")
ada:expect_next("dlg")
ada:send("b_i^2^0^2")
assert_eq(ada:expect_next("ivn").line, "ivn 2 0.0.0.0.0", "destroyed")
assert_eq(world.audit("Ada").clean, true)
assert_eq(world.audit_realm().clean, true)
assert_eq(content.reset().result, "applied", "back to the folder's content")
