-- Members, ranks and the family's talk (D163; docs/spec/families/families.md §4–§7): an invitation across channels
-- asks twice (`dlg #gjoin^0`, then `#gjoin^2`); a member joins, the history and the window follow; a keeper is named
-- and its rights changed (`fauth`); the notice and the quote of the day; family chat reaches the sender's channel as
-- `spk 1 <id> 1` and `say 1 -1 6`, the other channel as `say 1 -1 6`; a muted member is refused; a member leaves and
-- waits the rejoin cooldown; the head hands the family over only after its question.
setup({ channels = 2 })
local gia = quick_login("fam_gia")
local gib = quick_login("fam_gib")
local gic = quick_login("fam_gic")
local gid = quick_login("fam_gid", { channel = 2 })

-- Founded by a party of three.
-- A party of three (each join awaited: on a live server the lines of two clients may cross).
gia:send("pjoin 1 " .. gib.id)
gib:expect("dlg")
gib:send("pjoin 3 " .. gia.id)
gia:expect("pinit")
gia:send("pjoin 1 " .. gic.id)
gic:expect("dlg")
gic:send("pjoin 3 " .. gia.id)
gia:expect("pinit")
world.command("player.gold", { amount = "1000", player = "Gia" })
gia:send("n_run 23 0 2 1")
gia:expect("inbox")
gia:send("glmk Kin")
assert_eq(gia:expect("info").line, "info The family Kin has been founded!")
gia:received()
gib:received()
gic:received()
gid:received()

-- An invitation to a character on another channel: two questions, then it joins.
gia:send("%Familyinvite Gid")
assert_eq(gia:expect("info").line, "info A family invitation was sent to Gid.")
assert_eq(
    gid:expect("dlg").line,
    string.format("dlg #gjoin^0^%d #gjoin^1^%d Gia invites you to join the family Kin.", gia.id, gia.id)
)
gid:send("gjoin 0 " .. gia.id)
assert_eq(
    gid:expect("dlg").line,
    string.format("dlg #gjoin^2^%d #gjoin^1^%d Do you really want to join this family?", gia.id, gia.id)
)
gid:send("gjoin 2 " .. gia.id)
assert_eq(gid:expect("info").line, "info Gid has joined the family.")
assert_eq(gia:expect("fhis_stc").line, "fhis_stc")
assert_eq(gia:expect("info").line, "info Gid has joined the family.")
assert_eq(world.command("family.inspect", { player = "Gid" }).rank, 3, "a member")
gid:send("gjoin 2 " .. gia.id)
gid:expect_none("info")

-- The history, newest first: the join (inviter, member) after the founding.
gia:send("fhis_cts")
local history = gia:expect("ghis")
assert_eq(history.words[1], "0")
assert(string.match(history.words[2], "^11|Gia|Gid|%d+$"), history.line)

-- A member may not invite; the head names a keeper, then lets keepers withdraw from the warehouse.
gid:send("%Familyinvite Gib")
assert_eq(gid:expect("info").line, "info You do not have the right to do this.")
gia:send("%Familykeeper Appointment Gid")
assert_eq(gid:expect("info").line, "info Gid is now Keeper.")
assert_eq(world.command("family.inspect", { player = "Gid" }).rank, 2)
gia:received()
gid:send("fauth 2 4 2")
assert_eq(gid:expect("info").line, "info You do not have the right to do this.")
gia:send("fauth 2 4 2")
assert_eq(gia:expect("info").line, "info The family's rights have changed.")
assert_eq(world.command("family.inspect", { player = "Gid" }).warehouse, 2)
gia:send("fauth 3 2 1")
assert_eq(gia:expect("info").line, "info You do not have the right to do this.", "members have two rights")
gia:send("glist 0 2")
assert_eq(gia:expect("ginfo").line, "ginfo Kin Gia 0 1 0 100 4 5 0 1 1 1 1 2 1 0")

gib:received()
-- The notice: the members are told; the window shows it with `^` for its spaces; a member sees it at entry.
gia:send("%Notice Raid at eight")
assert_eq(gib:expect("info").line, "info The family notice has changed.")
gia:send("glist 0 2")
assert_eq(gia:expect("ginfo").line, "ginfo Kin Gia 0 1 0 100 4 5 0 1 1 1 1 2 1 0 Raid^at^eight")
gib:leave()
gib = login("fam_gib")
assert_eq(gib:expect("info").line, "info --- Family notice --- Raid at eight")

-- The quote of the day: once per UTC day.
gic:received()
gic:send("today_cts")
assert_eq(gic:expect("today_stc").line, "today_stc")
gic:send("%Today good day all")
assert_eq(gic:expect("info").line, "info Your message of the day has been written.")
gic:send("today_cts")
assert_eq(gic:expect("info").line, "info You have already written today's message.")
gia:received()
gia:send("glist 0 0")
gia:expect("gmbr")
gia:expect("gexp")
assert_eq(gia:expect("gmsg").line, string.format("gmsg %d|good\vday\vall", gic.id))

-- Family chat: `spk` and a `say` line on the sender's channel, a `say` line with the channel from another; a muted
-- member is refused.
gia:received()
gib:received()
gid:received()
gia:send(":hello^family")
assert_eq(gib:expect("spk").line, string.format("spk 1 %d 1 Gia hello family", gia.id))
assert_eq(gib:expect("say").line, "say 1 -1 6 [Gia]:hello family")
assert_eq(gia:expect("spk").line, string.format("spk 1 %d 1 Gia hello family", gia.id))
assert_eq(gia:expect("say").line, "say 1 -1 6 [Gia]:hello family")
assert_eq(gid:expect("say").line, "say 1 -1 6 <Channel: 1>[Gia]:hello family")
world.command("chat.mute", { player = "Gib", minutes = 5 })
gib:received()
gib:send(":can you hear me")
assert_eq(gib:expect("msg").message, "You are muted.")
gia:expect_none("spk")

-- A shout reaches every member on every channel.
gia:send("%Familyshout gather")
assert_eq(gid:expect("msg").line, "msg 0 <Family> Gia: gather")

-- A member leaves (the head may not), and waits the cooldown before it joins again.
gia:send("gleave")
assert_eq(gia:expect("info").line, "info The head of the family cannot leave it.")
gid:send("%Familyleave")
assert_eq(gid:expect("qna").line, "qna #gleave Do you really want to leave the family?")
gid:send("gleave")
assert_eq(gid:expect("fclear").line, "fclear")
assert_eq(gia:expect("info").line, "info Gid has left the family.")
assert_eq(world.command("family.inspect", { player = "Gid" }), nil)
gia:send("%Familyinvite Gid")
gid:expect("dlg")
gid:send("gjoin 2 " .. gia.id)
assert_eq(gid:expect("info").line, "info A family was left too recently to join another one.")

-- The head hands the family over to a deputy after its question; the old head becomes a deputy.
gia:send("%Familyhead Gib")
assert_eq(gia:expect("qna").line, string.format("qna #fmg^0^%d^1 Do you really want to make Gib the head of the family?", gib.id))
assert_eq(world.command("family.inspect", { player = "Gib" }).rank, 1, "not before the answer")
gia:send(string.format("fmg 0 %d 1", gib.id))
assert_eq(gia:expect("info").line, "info Gib is now Head.")
assert_eq(world.command("family.inspect", { player = "Gib" }).rank, 0)
assert_eq(world.command("family.inspect", { player = "Gia" }).rank, 1)

-- The new head disbands it (its warehouse is empty).
gib:send("glrm 1")
assert_eq(gia:expect("fclear").line, "fclear")
assert_eq(world.audit_realm().clean, true)
