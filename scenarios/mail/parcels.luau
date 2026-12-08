-- Parcels (D165; docs/spec/mail/parcels.md): a game master's `$parcel` makes a new item in escrow with the game
-- master's save (`created`, `sent` to "mail"); the receiver sees it at once on its own channel (`parcel 1` and a green
-- line); `pcl 2` claims it whole (its number kept) with the receiver's save and the parcel's row in one write
-- (`parcel 2` held until stored, the `ivn` after it); `pcl 5` deletes one (`parcel 7`); the next entry lists what is
-- left with the count line. `audit.check` and `audit.realm` stay clean throughout.
setup({ channels = 2 })
-- The game master's two lines after `$parcel`: the held "sent" line and the command's answer, in either order (the
-- answer comes first live, where the save takes time).
local function sent(client, name)
    local lines = { client:expect("say").message, client:expect("say").message }
    local want = "Parcel has been sent to " .. name .. "."
    assert(lines[1] == want or lines[2] == want, "no sent line: " .. lines[1] .. " | " .. lines[2])
end
local root = quick_login("root")
local ada = quick_login("ada", { channel = 2 })
root:received()
ada:received()

-- A live server's store holds earlier runs' transfers and parcels: the audit's counts are compared to these.
local base = world.audit_realm()
root:send("$parcel Ada 900 5")
sent(root, "Ada")
local listed = ada:expect("parcel")
assert(string.match(listed.line, "^parcel 1 1 1 4 0 %d+ Root 900 5 1$"), listed.line)
assert_eq(ada:expect("say").message, "You got a parcel.")
local realm = world.audit_realm()
assert_eq(realm.clean, true)
assert_eq(realm.escrowed - base.escrowed, 1, "the item is in escrow")
assert_eq(world.audit("Root").clean, true, "created then sent: not held, not stored")

-- A second one, an armour.
root:send("$parcel Ada 12")
sent(root, "Ada")
assert(string.match(ada:expect("parcel").line, "^parcel 1 1 2 4 0 %d+ Root 12 1 0$"))
ada:received()

-- Claimed: whole, into the first free slot of its pocket.
ada:send("pcl 2 1")
assert_eq(ada:expect("parcel").line, "parcel 2 1 1")
assert(string.match(ada:expect("ivn").line, "^ivn 1 0%.900%.5"), "the potions in main slot 0")
assert_eq(world.audit("Ada").clean, true)
realm = world.audit_realm()
assert_eq(realm.clean, true)
assert_eq(realm.escrowed - base.escrowed, 1, "only the armour left in escrow")
assert_eq(realm.received - base.received, 1)

-- A number this session never had, and the claimed one again: nothing.
ada:send("pcl 2 1")
ada:send("pcl 2 9")
ada:expect_none("parcel")

-- Deleted: the item ends in Ada's trail (received, destroyed), never stored.
ada:send("pcl 5 2")
assert_eq(ada:expect("parcel").line, "parcel 7 1 2")
assert_eq(world.audit("Ada").clean, true)
realm = world.audit_realm()
assert_eq(realm.clean, true)
assert_eq(realm.escrowed - base.escrowed, 0)

-- A parcel for a character offline, listed at its next entry with the count line.
ada:leave()
root:send("$parcel Ada 901 3")
sent(root, "Ada")
ada = login("ada", { channel = 2 })
local packets = ada:received()
assert(string.match(find(packets, "parcel").line, "^parcel 1 1 1 4 0 %d+ Root 901 3 1$"), "numbered from 1 again")
local count
for _, p in ipairs(packets) do
    if p.header == "say" and string.find(p.line, "mail(s)", 1, true) then
        count = p.line
    end
end
assert(count and string.find(count, "You have 1 mail(s) in your inbox.", 1, true), "the count line")

-- Nobody of that name.
root:send("$parcel Nobody 900")
assert_eq(root:expect("info").line, "info User not found!")
assert_eq(world.audit_realm().clean, true)
