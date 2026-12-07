-- Invitations (docs/spec/social/groups.md §2): an invitation asks with a dialog, the inviter told; a refusal tells the
-- inviter in yellow; an invitation expires after `[group] invite_timeout_ms` (60 s); an acceptance forms a group
-- with the inviter leading (`info`, the party list `pinit` of both members, the group tags `pidx` to the map); the
-- bars (`pst 1`) every second; group chat (`;text`) to every member, the sender too.
local ada = quick_login("ada")
local bo = quick_login("bo")
ada:received()
bo:received()

-- An invitation: the dialog to Bo, `info` to Ada.
ada:send("pjoin 1 " .. bo.id)
assert_eq(bo:expect("dlg").line, "dlg #pjoin^3^" .. ada.id .. " #pjoin^4^" .. ada.id .. " Player Ada has sent you a group request.")
assert_eq(ada:expect("info").line, "info Group request sent to player Bo.")

-- Bo declines: Ada gets a yellow line; a second answer finds no invitation.
bo:send("pjoin 4 " .. ada.id)
assert_eq(ada:expect("say").message, "Bo refused your group request.")
bo:send("pjoin 3 " .. ada.id)
bo:expect_none("pinit")
ada:expect_none("pinit")

-- An invitation expires after 60 s: accepting later does nothing.
ada:send("pjoin 1 " .. bo.id)
bo:expect("dlg")
time.advance(60000)
bo:send("pjoin 3 " .. ada.id)
bo:expect_none("pinit")
assert_eq(world.command("group.list"), {}, "no group")
ada:received()
bo:received()

-- Invited again and accepted: a group of Ada (leading) and Bo.
ada:send("pjoin 1 " .. bo.id)
bo:expect("dlg")
ada:expect("info")
bo:send("pjoin^3^" .. ada.id)
assert_eq(ada:expect("info").line, "info You are the group leader now!")
local groups = world.command("group.list")
assert_eq(#groups, 1)
assert_eq(groups[1].members, { "Ada", "Bo" }, "the inviter first: it leads")
assert_eq(groups[1].sharing, "by_order", "a new group shares by order")
local id = groups[1].id
-- `1|<id>|<slot>|<level>|<name>|<group>|<gender>|<class>|<morph>|<hero level>|0`: Bo is a level-81 martial artist (4).
local party = "pinit 2 1|" .. ada.id .. "|3|1|Ada|" .. id .. "|0|0|0|0|0 1|" .. bo.id .. "|4|81|Bo|" .. id .. "|1|4|0|0|0"
assert_eq(ada:expect("pinit").line, party, "the members in join order, self included")
local tags = "pidx " .. id .. " 1." .. ada.id .. " 1." .. bo.id
assert_eq(ada:expect("pidx").line, tags, "the group's tags to the map")
assert_eq(bo:expect("info").line, "info You joined the group of player Ada!")
assert_eq(bo:expect("pinit").line, party)

-- Every second, each member gets the other's bar.
time.advance(1000)
-- `pst 1 <id> <slot> <hp %> <mp %> <hp> <mp> <class> <gender> <morph>`: Bo's saved HP is below its maximum.
local bar = ada:expect("pst")
assert_eq(bar.line, "pst 1 " .. bo.id .. " 4 " .. bar.words[4] .. " 100 " .. world.player("Bo").hp .. " " .. world.player("Bo").mp .. " 4 1 0")
assert_eq(bo:expect("pst").words[2], tostring(ada.id), "Ada's bar to Bo")

-- Group chat: to both, cut to 60 characters.
ada:send(";hello^team")
assert_eq(ada:expect("spk").line, "spk 1 " .. ada.id .. " 3 Ada hello team", "the sender too")
assert_eq(bo:expect("spk").line, "spk 1 " .. ada.id .. " 3 Ada hello team")
bo:send(";" .. string.rep("x", 80))
assert_eq(ada:expect("spk").line, "spk 1 " .. bo.id .. " 3 Bo " .. string.rep("x", 60), "cut to 60")
bo:received()
bo:send(";   ")
bo:expect_none("spk")

-- Both in a group: another invitation is refused; Bo cannot invite Ada again either.
bo:send("pjoin 1 " .. ada.id)
assert_eq(bo:expect("info").line, "info You are already in a group!")
