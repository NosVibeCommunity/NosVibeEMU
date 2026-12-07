-- Membership (docs/spec/social/groups.md §3): whoever has a group keeps it and the other joins it; a group takes three;
-- a leader that leaves passes the lead to the first remaining member in join order (not the reference's
-- `ElementAt(1)`); a group left with one member disbands (`msg 0`, the party list solo, `pidx -1`).
local ada = quick_login("ada")
local bo = quick_login("bo")
local cy = quick_login("cy", { map = 1, x = 10, y = 6 })
local dee = quick_login("dee")
for _, c in { ada, bo, cy, dee } do
    c:received()
end

local function group(inviter, invited)
    inviter:send("pjoin 1 " .. invited.id)
    invited:expect("dlg")
    invited:send("pjoin 3 " .. inviter.id)
    invited:expect("pinit")
    for _, c in { ada, bo, cy, dee } do
        c:received()
    end
end

group(ada, bo)
-- Cy invites Bo, who is in a group: Bo accepts, and Cy joins Bo's group (Ada still leads).
group(cy, bo)
local groups = world.command("group.list")
assert_eq(groups[1].members, { "Ada", "Bo", "Cy" }, "Cy joined the group Bo is in, last in join order")
local id = groups[1].id
-- Full: Dee is refused at the invitation.
ada:send("pjoin 1 " .. dee.id)
assert_eq(ada:expect("info").line, "info Group is full.")
dee:expect_none("dlg")

-- The leader leaves: Bo, the next in join order, leads; Ada is told and solo again.
ada:send("pleave")
assert_eq(ada:expect("msg").line, "msg 0 You left the group.")
assert_eq(ada:expect("pinit").line, "pinit 0")
assert_eq(ada:expect("pidx").line, "pidx -1 1." .. ada.id)
assert_eq(bo:expect("info").line, "info You are the new group leader!")
assert_eq(bo:expect("pinit").words[1], "2", "two members left")
assert_eq(cy:expect("pidx").line, "pidx -1 1." .. ada.id, "Ada's tags to the map she shares with Cy")
assert_eq(cy:expect("pidx").line, "pidx " .. id .. " 1." .. bo.id .. " 1." .. cy.id)
assert_eq(world.command("group.list")[1].members, { "Bo", "Cy" })

-- Bo leaves: one member left, the group disbands.
cy:received()
bo:send("pleave")
assert_eq(bo:expect("msg").line, "msg 0 You left the group.")
assert_eq(cy:expect("msg").line, "msg 0 Group disbanded.")
assert_eq(cy:expect("pinit").line, "pinit 0")
assert_eq(cy:expect("pidx").line, "pidx -1 1." .. cy.id)
assert_eq(world.command("group.list"), {}, "disbanded")
-- Leaving again is nothing.
bo:received()
bo:send("pleave")
bo:expect_none("msg")
