-- Hero chat and the game master's shout (D160; docs/spec/chat/chat.md §5, §6): `hero` is a game master's (a player
-- is told in red), `msg 5 [<name>]: <text>` on every channel but to who blocks speakers; `chat.shout` shows `msg 2`
-- and a yellow Administrator line (the receiver's own ID) once to everyone on every channel.
setup({ channels = 2 })
local ada = quick_login("ada")
local root = quick_login("root")
local bo = quick_login("bo", { channel = 2 })
ada:received()
root:received()

ada:send("hero hello")
assert_eq(ada:expect("say").message, "You are not eligible to use this.")
bo:expect_none("msg")

root:send("hero Welcome^all")
assert_eq(bo:expect("msg").line, "msg 5 [Root]: Welcome all")
assert_eq(ada:expect("msg").line, "msg 5 [Root]: Welcome all")
bo:send("gop 10 1")
bo:received()
root:send("hero again")
assert_eq(ada:expect("msg").line, "msg 5 [Root]: again")
bo:expect_none("msg")

for _, client in ipairs({ ada, root, bo }) do
    client:received()
end
world.command("chat.shout", { message = "Server restarts soon" })
for _, client in ipairs({ ada, root, bo }) do
    assert_eq(client:expect("msg").line, "msg 2 Server restarts soon")
    local said = client:expect("say")
    assert_eq({ said.id, said.color, said.message }, { client.id, 10, "(Administrator): Server restarts soon" })
    client:expect_none("msg")
    client:expect_none("say")
end
