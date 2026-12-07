-- A group across maps and the world (docs/spec/social/groups.md §3, §5): a map change keeps the group (its tags go to
-- the new map, the mover's party list again); a joiner sees the tags of a group standing there; a disconnect leaves
-- the group (here: it disbands) and drops the leaver's pending invitations.
local ada = quick_login("ada")
local bo = quick_login("bo")
local dee = quick_login("dee")
ada:received()
bo:received()
dee:received()

ada:send("pjoin 1 " .. bo.id)
bo:expect("dlg")
bo:send("pjoin 3 " .. ada.id)
bo:expect("pinit")
local id = world.command("group.list")[1].id
local tags = "pidx " .. id .. " 1." .. ada.id .. " 1." .. bo.id
assert_eq(dee:expect("pidx").line, tags, "a bystander on the map sees the tags")
ada:received()
bo:received()

-- Bo changes map: still grouped; its party list and tags on the field.
world.teleport("Bo", 2, 5, 5)
local join = bo:expect_join()
assert_eq(find(join, "pinit").words[1], "2", "the party list at the map join")
assert_eq(find(join, "pidx").line, tags, "its tags on the new map")
assert_eq(ada:expect("pinit").words[1], "2", "the others' lists again")
assert_eq(#world.command("group.list"), 1, "a map change keeps the group")

-- A joiner of the field sees the group's tags.
local cy = quick_login("cy")
assert_eq(find(cy.join, "pidx").line, tags, "the tags of a group standing there")

-- Dee invites Ada, then Ada disconnects: the group disbands and Dee's invitation of Ada goes.
dee:send("pjoin 1 " .. ada.id)
ada:expect("dlg")
bo:received()
ada:leave()
assert_eq(bo:expect("msg").line, "msg 0 Group disbanded.")
assert_eq(bo:expect("pinit").line, "pinit 0")
assert_eq(world.command("group.list"), {})
local back = login("ada")
back:send("pjoin 3 " .. dee.id)
back:expect_none("pinit")
