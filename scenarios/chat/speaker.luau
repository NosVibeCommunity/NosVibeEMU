-- Speakers (D160; docs/spec/chat/chat.md §4): `u_i` on a speaker opens the text box (`guri 10 3 1 <id>`); the client's
-- `guri 4 3` with the text is shouted on every channel (`social.toml` speaker_scope = "realm") as `say <receiver's own
-- id> 13 <Speaker> [<name>]: <text>`, after the checks, the limited speaker spent first; 20 s apart; skipped: who
-- blocks speakers (`gop 10 1`) and who blacklists the sender. The item speaker (`guri 4 … 999 <pocket> <slot>`) shows
-- the item (`sayitemt`).
setup({ channels = 2 })
local ada = quick_login("ada")
local bo = quick_login("bo", { channel = 2 })
local cy = quick_login("cy")
local dee = quick_login("dee")
world.create_item("Ada", 1271, 1)
world.create_item("Ada", 1270, 1)
world.create_item("Ada", 1, 1)
ada:received()
cy:received()
dee:received()

dee:send("gop 10 1")
assert_eq(dee:expect("msg").message, "Speakers disabled")
cy:send("blins " .. ada.id)
cy:expect("blinit")

-- The text box.
ada:send("u_i 1 " .. ada.id .. " 2 1")
assert_eq(ada:expect("guri").line, "guri 10 3 1 " .. ada.id)
ada:expect_none("ivn")

ada:send("guri 4 3 " .. ada.id .. " 0 hello^everyone")
local spent = ada:expect("ivn")
assert_eq(spent.line, "ivn 2 1.0.0.0.0", "the limited speaker (1270, slot 1) first")
local heard = bo:expect("say")
assert_eq({ heard.id, heard.color, heard.message }, { bo.id, 13, "<Speaker> [Ada]: hello everyone" })
assert_eq(ada:expect("say").id, ada.id, "the sender hears it too")
cy:expect_none("say")
dee:expect_none("say")

-- 20 s apart: dropped, nothing spent.
ada:send("guri 4 3 " .. ada.id .. " 0 again")
ada:expect_none("ivn")
bo:expect_none("say")
time.advance(20000)

-- The item speaker: the sword in the equipment pocket, its name between braces.
ada:send("guri 4 1 " .. ada.id .. " 999 0 0 look at {Sword} now")
assert_eq(ada:expect("ivn").line, "ivn 2 0.0.0.0.0", "the second speaker")
local item = bo:expect("sayitemt")
assert_eq(
    { item.id, item.color, item.vnum, item.name, item.message, item.info },
    { ada.id, 17, 1, "Ada", "look|at|{%s}|now", "IconInfo 1" }
)
cy:expect_none("sayitemt")
dee:expect_none("sayitemt")

-- No speaker left: nothing.
time.advance(20000)
ada:send("guri 4 3 " .. ada.id .. " 0 nothing left")
bo:expect_none("say")
assert_eq(world.audit("Ada").clean, true)
