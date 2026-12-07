-- Founding and disbanding a family (D163; docs/spec/families/families.md §2, §3): Mimi Mentor (placement 10, client
-- ID 1) asks the name (`inbox #glmk^`) of a party of three who have chosen a profession; the name, the party and the
-- fee are checked before anything changes; the fee and the family are stored in one write (the save fails once: the
-- answer is held, the family not made, until the retry stores both); the head is the founder, the two others
-- deputies; only the head disbands; the family's members are told and their windows cleared.
local fia = quick_login("fam_fia")
local fib = quick_login("fam_fib")
local fic = quick_login("fam_fic")

-- A party of two is not enough.
fia:send("pjoin 1 " .. fib.id)
fib:expect("dlg")
fib:send("pjoin 3 " .. fia.id)
fia:expect("pinit")
fia:received()
fib:received()
fic:received()
fia:send("n_run 23 0 2 1")
assert_eq(fia:expect("info").line, "info You need a party of three to found a family.")
fia:expect_none("inbox")

fia:send("pjoin 1 " .. fic.id)
fic:expect("dlg")
fic:send("pjoin 3 " .. fia.id)
fia:expect("pinit")
fia:received()
fib:received()
fic:received()

-- The prompt; then a name the rule refuses, and a fee the founder lacks: nothing changes.
fia:send("n_run 23 0 2 1")
assert_eq(fia:expect("inbox").line, "inbox #glmk^ 14 1 191")
fia:send("glmk Ab")
assert_eq(fia:expect("info").line, "info The family name must be 3 to 20 letters, digits, _, - or *.")
fia:send("glmk Hearth")
assert_eq(fia:expect("info").line, "info Not enough gold.")
assert_eq(world.command("family.inspect", { player = "Fia" }), nil)

-- The database is down for the first write: the gold and the family wait for the retry.
world.command("player.gold", { amount = "5000", player = "Fia" })
fia:expect("gold")
world.fail_saves(1)
fia:send("glmk Hearth")
fia:expect_none("gold")
assert_eq(world.command("family.inspect", { player = "Fia" }), nil, "not made before the write is stored")
fib:expect_none("gidx")
time.advance(10000)
assert_eq(fia:expect("gold").line, "gold 4000 0", "the fee, with the family")
assert_eq(fia:expect("info").line, "info The family Hearth has been founded!")
assert_eq(fib:expect("info").line, "info The family Hearth has been founded!")
assert_eq(fic:expect("info").line, "info The family Hearth has been founded!")

local head = world.command("family.inspect", { player = "Fia" })
assert_eq({ head.name, head.level, head.rank, head.capacity, head.stash }, { "Hearth", 1, 0, 5, 0 })
assert(head.faction == 1 or head.faction == 2, "a faction drawn")
assert_eq(world.command("family.inspect", { player = "Fib" }).rank, 1, "a deputy")
assert_eq(world.command("family.inspect", { player = "Fic" }).rank, 1, "a deputy")

-- The window: the information line (the head's rank, 3 of 5 members) and the members.
fia:send("glist 0 2")
assert_eq(fia:expect("ginfo").line, "ginfo Hearth Fia 0 1 0 100 3 5 0 1 1 1 1 1 1 0")
fia:send("glist 0 0")
local members = fia:expect("gmbr")
assert_eq(#members.words, 4, "the three founders")
assert_eq(fia:expect("gexp").line, string.format("gexp %d|0 %d|0 %d|0", fia.id, fib.id, fic.id))

-- A member founds no other family.
fia:send("n_run 23 0 2 1")
assert_eq(fia:expect("info").line, "info This character is already in a family.")

-- Only the head disbands: a deputy is refused, the head asked first.
fib:send("glrm 1")
assert_eq(fib:expect("info").line, "info You do not have the right to do this.")
fia:send("n_run 23 1 2 1")
assert_eq(fia:expect("qna").line, "qna #glrm^1 Do you really want to disband the family?")
fia:send("glrm 1")
assert_eq(fia:expect("fclear").line, "fclear")
assert_eq(fia:expect("info").line, "info The family has been disbanded.")
assert_eq(fib:expect("fclear").line, "fclear")
assert_eq(fic:expect("info").line, "info The family has been disbanded.")
assert_eq(world.command("family.inspect", { player = "Fib" }), nil)

-- A member who left waits for the rejoin cooldown (24 hours) before it founds or joins another.
world.command("player.gold", { amount = "5000", player = "Fia" })
fia:received()
fia:send("n_run 23 0 2 1")
fia:expect("inbox")
fia:send("glmk Hearth2")
assert_eq(fia:expect("info").line, "info A family was left too recently to join another one.")

assert_eq(world.audit("Fia").clean, true)
assert_eq(world.audit_realm().clean, true)
