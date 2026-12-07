-- The rules of a note (D165; docs/spec/mail/notes.md §3): one note every 5 s per sender; a receiver's blacklist
-- stops notes from the characters on it; at most 50 notes in an inbox and 50 in an outbox (the receiver's inbox and
-- the sender's own outbox both count: a reference counted the sender's only); a note to a character offline waits for
-- its next entry.
local ada = quick_login("ada")
local bo = quick_login("bo")
local cy = quick_login("cy")
ada:received()
bo:received()

-- The cooldown.
ada:send("pst 1 1 0 0 0 Bo First")
ada:expect("post")
ada:send("pst 1 1 0 0 0 Bo Second")
assert_eq(ada:expect("info").line, "info You can send a note only every few seconds.")
time.advance(5000)
ada:send("pst 1 1 0 0 0 Bo Second")
ada:expect("post")
bo:received()

-- Offline: Cy reads it at its next entry.
local cy_id = cy.id
cy:leave()
time.advance(5000)
ada:send("pst 1 1 0 0 0 Cy While" .. "\u{b}" .. "away Hello")
ada:expect("post")
cy = login("cy")
local found
for _, p in ipairs(cy:received()) do
    if p.header == "post" then
        found = p.line
    end
end
assert(found and string.match(found, "^post 1 1 %d+ 0 0 %d+ Ada While\u{b}away$"), tostring(found))

-- The blacklist: Bo blacklists Ada, whose notes are refused; taken off, they go again.
bo:send("blins " .. ada.id)
bo:received()
time.advance(5000)
ada:send("pst 1 1 0 0 0 Bo Hello")
assert_eq(ada:expect("info").line, "info You have been blocked.")
bo:expect_none("post")
bo:send("bldel " .. ada.id)
bo:received()

-- The limits: Ada has sent 3 (2 to Bo, 1 to Cy); 47 more fill its outbox (Bo's inbox: 49).
for _ = 1, 47 do
    time.advance(5000)
    ada:send("pst 1 1 0 0 0 Bo Fill")
    ada:expect("post")
end
time.advance(5000)
ada:send("pst 1 1 0 0 0 Bo Over")
assert_eq(ada:expect("info").line, "info Your outbox is full.")
-- Cy fills Bo's inbox (50); the next is refused for the receiver's inbox.
cy:send("pst 1 1 0 0 0 Bo Fifty")
cy:expect("post")
time.advance(5000)
cy:send("pst 1 1 0 0 0 Bo Over")
assert_eq(cy:expect("info").line, "info The receiver's inbox is full.")
-- Bo deletes one: Cy's next goes.
bo:received()
local last
bo:leave()
bo = login("bo")
for _, p in ipairs(bo:received()) do
    if p.header == "post" then
        last = string.match(p.line, "^post 1 1 (%d+)")
    end
end
bo:send("pst 2 1 " .. last)
bo:expect("post")
time.advance(5000)
cy:send("pst 1 1 0 0 0 Bo Again")
cy:expect("post")
