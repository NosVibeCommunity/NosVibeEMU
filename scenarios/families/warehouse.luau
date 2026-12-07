-- Family experience, Salim's upgrades and the atomic family warehouse (D163, D164; docs/spec/families/families.md
-- §8, docs/spec/families/warehouse.md): a game master's family experience raises the level; Salim's shop (menu 5)
-- lists each upgrade's state and its head buys them with gold, the gold and the upgrade stored together; the attack
-- and defence upgrade reaches the members' summaries; the warehouse takes an item whole or a stack's part, `sent` to
-- the family and `received` back by another member; a withdrawal needs room and never reaches the mail; a disband
-- waits for the warehouse to be empty; every audit is clean.
-- The realm audit's counts are the store's (a live server's holds earlier scenarios' transfers): read as changes.
local base = world.audit_realm()
local hia = quick_login("fam_hia")
local hib = quick_login("fam_hib")
local hic = quick_login("fam_hic")

-- A party of three (each join awaited: on a live server the lines of two clients may cross).
hia:send("pjoin 1 " .. hib.id)
hib:expect("dlg")
hib:send("pjoin 3 " .. hia.id)
hia:expect("pinit")
hia:send("pjoin 1 " .. hic.id)
hic:expect("dlg")
hic:send("pjoin 3 " .. hia.id)
hia:expect("pinit")
world.command("player.gold", { amount = "10000", player = "Hia" })
hia:send("n_run 23 0 2 1")
hia:expect("inbox")
hia:send("glmk Vault")
assert_eq(hia:expect("info").line, "info The family Vault has been founded!")
hia:received()
hib:received()
hic:received()

-- No warehouse yet.
hia:send("n_run 1600 0 2 2")
assert_eq(hia:expect("info").line, "info The family has no warehouse.")

-- Salim's shop: each upgrade with its state (0 available, 2 not yet: the family's level, the upgrade before).
hia:send("shopping 0 0 2 2")
assert_eq(hia:expect("n_inv").line, "n_inv 2 2 0 1280|2|0 1281|2|1 1282|0|2 1283|2|3 1284|2|4")

-- Family experience from a game master: level 2 at 100 (`families.toml`), written in the history.
assert_eq(world.command("family.xp", { player = "Hia", amount = 150 }).amount, 150)
assert_eq(hia:expect("info").line, "info The family has reached level 2!")
assert_eq(world.command("family.inspect", { player = "Hib" }).level, 2)
hia:send("fhis_cts")
local history = hia:expect("ghis")
assert(string.match(history.words[2], "^5|2|%d+$"), history.line)
assert(string.match(history.words[3], "^4|Hia|150|%d+$"), history.line)
hia:received()

-- A deputy may not buy; the head buys the warehouse (500) and the attack and defence (1,000).
hib:send("shopping 0 0 2 2")
hib:expect("n_inv")
hib:send("buy 2 2 2 1")
assert_eq(hib:expect("s_memo").line, "s_memo 3 Only the head of the family can buy family upgrades.")
hia:send("shopping 0 0 2 2")
assert_eq(hia:expect("n_inv").line, "n_inv 2 2 0 1280|0|0 1281|2|1 1282|0|2 1283|2|3 1284|0|4")
hia:send("buy 2 2 2 1")
assert_eq(hia:expect("gold").line, "gold 8500 0")
assert_eq(hia:expect("info").line, "info The family has a new upgrade!")
hia:send("buy 2 2 2 1")
assert_eq(hia:expect("info").line, "info The family already has this upgrade.")
hia:send("n_run 1602 0 2 2")
assert_eq(hia:expect("info").line, "info The family already has this upgrade.", "the same upgrade by Salim's button")
hia:send("buy 2 2 0 1")
assert_eq(hia:expect("gold").line, "gold 7500 0")
local summary = world.command("family.inspect", { player = "Hic" })
assert_eq({ summary.stash, summary.attack_defence, summary.capacity }, { 3, 1, 5 })
-- The attack and defence upgrade: +1 % dealt and -1 % received, on every member's sheet.
local buckets = {}
for _, bucket in ipairs(hic:stats().buckets) do
    buckets[bucket.bucket] = bucket.total
end
assert_eq({ buckets["dmg.total.family"], buckets["dmg.total.received"] }, { 1, -1 })
assert_eq(world.command("family.inspect", { player = "Hia" }).upgrades, { 1280, 1282 }, "by item")

-- The warehouse: three slots. A stack's part and a weapon go in; the inventory keeps the rest.
world.create_item("Hia", 1002, 10)
world.create_item("Hia", 1)
hia:received()
hia:send("n_run 1600 0 2 2")
assert_eq(hia:expect("f_stash_all").line, "f_stash_all 3")
hia:send("f_deposit 2 0 4 0")
assert_eq(hia:expect("f_stash").line, "f_stash 0.1002.2.4.0.0.0")
hia:send("f_deposit 0 0 1 1")
assert_eq(hia:expect("f_stash").line, "f_stash 1.1.0.1.0.0.0")
hia:send("f_deposit 2 0 6 0")
assert_eq(hia:expect("f_stash").line, "f_stash 0.1002.2.10.0.0.0", "merged into the stack")
hia:send("f_deposit 2 0 1 2")
hia:expect_none("f_stash")
local items = hia:items().items
assert_eq(#items, 0, "both went in")

-- The history of the warehouse, newest first.
hia:send("fslog_cts")
assert_eq(hia:expect("fslog_stc").line, "fslog_stc -1 0|Hia|1002|6|0 0|Hia|1|1|0 0|Hia|1002|4|0")
local realm = world.audit_realm()
assert_eq(
    { realm.clean, realm.sent - base.sent, realm.received - base.received, realm.escrowed - base.escrowed },
    { true, 2, 0, 2 },
    "the part and the weapon sent, each held by the warehouse; the merged part destroyed into the stack"
)

-- Disbanding waits for the warehouse to be empty.
hia:send("glrm 1")
assert_eq(hia:expect("info").line, "info Empty the family warehouse before disbanding the family.")

-- A deputy withdraws: a part of the stack (a new item), then the weapon whole (received back by its transfer).
hib:send("n_run 1600 0 2 2")
assert_eq(hib:expect("f_stash_all").line, "f_stash_all 3 0.1002.2.10.0.0.0 1.1.0.1.0.0.0")
hib:send("f_withdraw 0 3")
assert_eq(hib:expect("f_stash").line, "f_stash 0.1002.2.7.0.0.0")
hib:send("f_withdraw 1 1")
assert_eq(hib:expect("f_stash").line, "f_stash 1.-1.0.0.0")
hib:send("f_repos 0 2 2")
assert_eq(hib:expect("f_stash").line, "f_stash 0.1002.2.5.0.0.0", "split inside the warehouse")
assert_eq(hib:expect("f_stash").line, "f_stash 2.1002.2.2.0.0.0")
realm = world.audit_realm()
assert_eq(
    { realm.clean, realm.sent - base.sent, realm.received - base.received, realm.escrowed - base.escrowed },
    { true, 2, 1, 2 },
    "the weapon received back"
)

-- The rest out; then the head disbands.
hib:send("f_withdraw 0 5")
hib:expect("f_stash")
hib:send("f_withdraw 2 2")
hib:expect("f_stash")
assert_eq(#hib:items().items, 4, "each withdrawal in a slot of its own")
hia:send("glrm 1")
assert_eq(hia:expect("fclear").line, "fclear")
assert_eq(world.audit("Hia").clean, true)
assert_eq(world.audit("Hib").clean, true)
assert_eq(world.audit_realm().clean, true)
