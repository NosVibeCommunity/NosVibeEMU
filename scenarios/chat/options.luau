-- The character's options (D158; docs/spec/social/options.md): `gop` keeps the client's polarity, answers in the middle
-- of the screen and with `stat`, whose last field carries every option; saved with the character; the hidden hat shows
-- in `eq` to the map.
local ada = quick_login("ada")
local bo = quick_login("bo")
ada:received()
-- A new character: quick get up (1024), the interface (65536), the mouse aim lock off (256).
assert_eq(find(ada.join, "stat").options, 1024 + 65536 + 256)

ada:send("gop 4 0")
assert_eq(ada:expect("msg").message, "Whispers disabled")
assert_eq(ada:expect("stat").options, 1024 + 65536 + 256 + 8)
ada:send("gop 9 1")
assert_eq(ada:expect("msg").message, "Mouse lock enabled")
assert_eq(ada:expect("stat").options, 1024 + 65536 + 8)
ada:send("gop 6 0")
assert_eq(ada:expect("msg").message, "After death your NosMate will return to Miniland.")
assert_eq(ada:expect("stat").options, 1024 + 65536 + 8 + 64)

ada:send("gop 16 0")
assert_eq(ada:expect("msg").message, "Hat is now hidden")
local eq = bo:expect("eq")
assert_eq(eq.character, ada.id)

-- Saved: the next entry draws them.
ada:leave()
ada = login("ada")
assert_eq(find(ada.join, "stat").options, 1024 + 65536 + 8 + 64 + 32768)
