-- Map chat (D160; docs/spec/chat/chat.md §2): `say` goes to the rest of the speaker's map instance in colour 0, cut to
-- 60 characters and trimmed; an empty line goes nowhere; the maps `world.toml` links for chat hear it in their colour
-- (the synthetic town 1 and its twin 5: 30 one way, 31 the other); another map hears nothing.
local ada = quick_login("ada")
local bo = quick_login("bo")
local cy = quick_login("cy")
local eve = quick_login("eve", { map = 5, x = 12, y = 6 })
ada:received()
bo:received()
eve:received()

ada:send("say hello^there")
local heard = bo:expect("say")
assert_eq({ heard.kind, heard.id, heard.color, heard.message }, { 1, ada.id, 0, "hello there" })
ada:expect_none("say")
cy:expect_none("say")
local linked = eve:expect("say")
assert_eq({ linked.id, linked.color, linked.message }, { ada.id, 30, "hello there" }, "the linked map, colour 30")

-- And back: the twin's line reaches the town in colour 31, never twice.
eve:send("say from the sea")
local back = ada:expect("say")
assert_eq({ back.id, back.color, back.message }, { eve.id, 31, "from the sea" })
ada:expect_none("say")
assert_eq(bo:expect("say").color, 31)

-- Cut to 60 characters, then trimmed; nothing left is no line.
ada:send("say " .. string.rep("a", 59) .. " tail")
assert_eq(bo:expect("say").message, string.rep("a", 59))
eve:received()
ada:send("say ^^^")
bo:expect_none("say")
eve:expect_none("say")
