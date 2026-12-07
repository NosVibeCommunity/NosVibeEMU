-- A whole item moves from one player to another in one joint save (D155, D156; docs/spec/economy/durability.md §6,
-- docs/spec/economy/audit.md): `sent` and `received` item events with the transfer's number, both answers held until
-- the joint save is stored. The database is down for the first write: both are told once, the retry writes both at
-- once (never one without the other), and the audits are clean after.
-- The realm audit's counts are the store's (a live server's holds earlier scenarios' transfers): read as changes.
local base = world.audit_realm()
local ada = quick_login("ada")
local bo = quick_login("bo")
world.create_item("Ada", 1)
ada:received()
bo:received()
-- The created sword is stored before the transfer (the audit reads the store).
time.advance(60000)
assert_eq(world.audit("Ada").clean, true, "the sword is stored with Ada")

-- A live server's store holds earlier scripts' transfers: the audit's counts are compared to these.
local base = world.audit_realm()
world.fail_saves(1)
local moved = world.command("item.transfer", { player = "Ada", to = "Bo", pocket = 0, slot = 0 })
assert_eq(moved.to_slot, 0)
assert_eq(ada:expect("say").message, "Saving is delayed; the result shows once it is stored.", "the giver told once")
assert_eq(bo:expect("say").message, "Saving is delayed; the result shows once it is stored.", "the taker told once")
ada:expect_none("say")
bo:expect_none("say")
-- Neither is stored: the store still holds the sword with Ada, and no transfer.
assert_eq(world.audit("Ada").clean, true, "nothing of the transfer stored")
assert_eq(world.audit_realm().clean, true)
assert_eq(world.audit_realm().sent - base.sent, 0)
-- Busy while the answer is held.
local ok, why = pcall(world.command, "item.transfer", { player = "Bo", to = "Ada", pocket = 0, slot = 0 })
assert_eq(ok, false, "busy while the answers are held")
assert(string.find(tostring(why), "waits for its save", 1, true), tostring(why))

-- The retry writes the joint save whole: both answers show.
time.advance(10000)
assert_eq(ada:expect("say").message, "Given: item 1 x1.")
assert_eq(bo:expect("say").message, "Received: item 1 x1.")
assert_eq(world.audit("Ada").clean, true, "Ada's trail ends with the sent sword")
assert_eq(world.audit("Bo").clean, true, "Bo's trail starts with the received sword")
local realm = world.audit_realm()
assert_eq(realm.clean, true, "the transfer is paired")
assert_eq({ realm.sent - base.sent, realm.received - base.received }, { 1, 1 })

-- And back: a second transfer of the same item pairs with its own number.
world.command("item.transfer", { player = "Bo", to = "Ada", pocket = 0, slot = 0 })
assert_eq(bo:expect("say").message, "Given: item 1 x1.")
assert_eq(ada:expect("say").message, "Received: item 1 x1.")
assert_eq(world.audit("Ada").clean, true)
assert_eq(world.audit("Bo").clean, true)
assert_eq(world.audit_realm().clean, true)
assert_eq(world.audit_realm().sent - base.sent, 2)
