-- A parcel's claim is durable (D156, D165; docs/spec/mail/parcels.md §3): the item and the parcel's row are written in
-- one transaction with the receiver's save, `parcel 2` held until it is stored. The database is down for the first
-- write: the claim waits (the player told once, the parcel reserved: a second claim is refused as busy), the retry
-- stores both; a failed claim followed by a logout is stored whole by the final save. A full pocket refuses with `parcel 5` and changes nothing (never sent back to mail).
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
local crammed = quick_login("crammed", { channel = 2 })
root:received()
ada:received()
crammed:received()

-- A live server's store holds earlier runs' transfers and parcels: the audit's counts are compared to these.
local base = world.audit_realm()
root:send("$parcel Ada 900 2")
sent(root, "Ada")
ada:expect("parcel")
ada:received()

-- The save fails; the answer waits, the reservation stays.
world.fail_saves(1)
ada:send("pcl 2 1")
assert_eq(ada:expect("say").message, "Saving is delayed; the result shows once it is stored.")
ada:expect_none("parcel")
ada:send("pcl 2 1")
assert_eq(ada:expect("say").message, "An earlier action is still being saved; try again.")
assert_eq(world.audit_realm().escrowed - base.escrowed, 1, "nothing stored yet: still in escrow")

-- The retry stores the item and the parcel's row together.
time.advance(10000)
assert_eq(ada:expect("parcel").line, "parcel 2 1 1")
assert(string.match(ada:expect("ivn").line, "^ivn 1 0%.900%.2"))
local realm = world.audit_realm()
assert_eq(realm.clean, true)
assert_eq(realm.escrowed - base.escrowed, 0)
assert_eq(world.audit("Ada").clean, true)

-- A claim whose save fails, then a logout: the final save joins the claim's write and stores it whole; the next
-- entry has the item, and no parcel waits.
root:send("$parcel Ada 901 1")
sent(root, "Ada")
ada:expect("parcel")
ada:received()
world.fail_saves(1)
ada:send("pcl 2 2")
ada:expect("say")
ada:leave()
local realm_after = world.audit_realm()
assert_eq(realm_after.clean, true)
assert_eq(realm_after.escrowed - base.escrowed, 0, "the final save stored the claim")
ada = login("ada", { channel = 2 })
local listed
for _, p in ipairs(ada:received()) do
    if p.header == "parcel" then
        listed = p.line
    end
end
assert_eq(listed, nil, "no parcel waits")
local held = 0
for _, item in ipairs(ada:items().items) do
    if item.vnum == 901 then
        held += item.amount
    end
end
assert_eq(held, 1, "the claimed item is stored")
assert_eq(world.audit("Ada").clean, true)

-- A full pocket: `parcel 5`, the parcel stays.
root:send("$parcel Crammed 12")
sent(root, "Crammed")
crammed:expect("parcel")
crammed:received()
crammed:send("pcl 2 1")
assert_eq(crammed:expect("parcel").line, "parcel 5 1 1")
crammed:expect_none("ivn")
realm = world.audit_realm()
assert_eq(realm.clean, true)
assert_eq(realm.escrowed - base.escrowed, 1)
assert_eq(world.audit("Crammed").clean, true)
-- Deleted instead.
crammed:send("pcl 5 1")
assert_eq(crammed:expect("parcel").line, "parcel 7 1 1")
assert_eq(world.audit_realm().escrowed - base.escrowed, 0)
assert_eq(world.audit("Crammed").clean, true)
assert_eq(world.audit("Root").clean, true)
