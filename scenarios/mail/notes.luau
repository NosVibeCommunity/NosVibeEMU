-- Notes (D165; docs/spec/mail/notes.md): `pst 1` sends a note (spaces as 0x0B, cut to 30 and 200 characters) to a
-- character by name on any channel: the sender's outbox gets `post 1 2`, the receiver's inbox `post 1 1` and a green
-- line at once on its own channel; `pst 3` opens it (`post 5` with the sender's look, marked opened); `pst 2` deletes it
-- from one side only, stored at once: after a logout and a new entry the deleted note stays deleted on that side and is
-- still there on the other; deleted on both sides, it is gone. A note to oneself and to nobody is refused.
setup({ channels = 2 })
local ada = quick_login("ada")
local bo = quick_login("bo", { channel = 2 })
ada:received()
bo:received()

local B = "\u{b}"
ada:send("pst 1 1 0 0 0 bo Hello" .. B .. "Bo How" .. B .. "are" .. B .. "you?")
local out = ada:expect("post")
assert(string.match(out.line, "^post 1 2 (%d+) 0 0 %d+ Bo Hello\u{b}Bo$"), out.line)
local id = string.match(out.line, "^post 1 2 (%d+)")
local inbox = bo:expect("post")
assert_eq(inbox.line, (string.gsub(out.line, "^post 1 2 (%d+) 0 0 (%d+) Bo", "post 1 1 %1 0 0 %2 Ada")))
assert_eq(bo:expect("say").message, "A new note has arrived!")

-- Opened by the receiver: the content, marked opened; by the sender: its copy, not marked.
bo:send("pst 3 1 " .. id)
assert_eq(
    bo:expect("post").line,
    "post 5 1 " .. id .. " 0 0 0 0 -1 0 0 0 -1.-1.-1.-1.-1.-1.-1.-1.-1.-1.-1 Ada Hello" .. B .. "Bo How" .. B .. "are"
        .. B .. "you?"
)
ada:send("pst 3 2 " .. id)
assert(string.match(ada:expect("post").line, "^post 5 2 " .. id .. " "))

-- The receiver deletes it: gone from its inbox, still in the sender's outbox, after both log in again.
bo:send("pst 2 1 " .. id)
assert_eq(bo:expect("post").line, "post 2 1 " .. id)
bo:send("pst 3 1 " .. id)
bo:expect_none("post")
bo:leave()
ada:leave()
bo = login("bo", { channel = 2 })
ada = login("ada")
local function posts(client)
    local lines = {}
    for _, p in ipairs(client:received()) do
        if p.header == "post" then
            table.insert(lines, p.line)
        end
    end
    return lines
end
assert_eq(#posts(bo), 0, "Bo's delete stays after a new entry")
local kept = posts(ada)
assert_eq(#kept, 1, "Ada's copy is kept")
assert(string.match(kept[1], "^post 1 2 " .. id .. " 0 1 %d+ Bo Hello\u{b}Bo$"), "listed opened: " .. kept[1])

-- The sender deletes it too: the note is gone for good.
ada:send("pst 2 2 " .. id)
assert_eq(ada:expect("post").line, "post 2 2 " .. id)
ada:leave()
ada = login("ada")
assert_eq(#posts(ada), 0)

-- A title only (a reference fails there), a note to oneself (any case), to nobody, a line without a receiver.
time.advance(5000)
ada:send("pst 1 1 0 0 0 Bo Short")
assert(string.match(ada:expect("post").line, "^post 1 2 %d+ 0 0 %d+ Bo Short$"))
ada:send("pst 1 1 0 0 0 ADA Me")
assert_eq(ada:expect("info").line, "info You cannot send a note to yourself.")
time.advance(5000)
ada:send("pst 1 1 0 0 0 Nobody Hi there")
assert_eq(ada:expect("info").line, "info User not found!")
ada:send("pst 1 1 0 0 0")
ada:expect_none("post")

-- Cut to 30 and 200 characters.
time.advance(5000)
ada:send("pst 1 1 0 0 0 Bo " .. string.rep("t", 40) .. " " .. string.rep("m", 300))
local cut = ada:expect("post")
assert(string.match(cut.line, "^post 1 2 %d+ 0 0 %d+ Bo " .. string.rep("t", 30) .. "$"), cut.line)
local cut_id = string.match(cut.line, "^post 1 2 (%d+)")
ada:send("pst 3 2 " .. cut_id)
assert(string.match(ada:expect("post").line, " " .. string.rep("m", 200) .. "$"))
