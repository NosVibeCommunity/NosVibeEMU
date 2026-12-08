-- A realm operation saved with its player (D156; docs/spec/economy/durability.md §6, docs/spec/realm/coordinator.md
-- §5): the realm reserves the operation's key, the player's shard saves the player with the operation's rows in one
-- write (`SaveWith`), the answer held until it is stored; the realm makes the operation final once the save worker
-- says so. The database is down for the first write: the reservation stays (a second operation on its key is refused
-- as taken), the retry stores it, and the key is free again. The players are on two channels: the realm is one.
setup({ channels = 2 })
local ada = quick_login("ada")
local bo = quick_login("bo", { channel = 2 })
ada:received()
bo:received()

-- The realm numbers its operations (a live server's count goes on from earlier runs).
local function stored(client, what)
    local message = client:expect("say").message
    assert(string.match(message, "^Realm probe %d+ stored%.$"), what .. ": " .. message)
end

-- Reserved and stored at once.
assert_eq(world.command("realm.probe", { player = "Ada", key = 7 }).requested, 7)
stored(ada, "the first operation")

-- The save fails: the player is told once, the key stays reserved across channels.
world.fail_saves(1)
world.command("realm.probe", { player = "Ada", key = 7 })
assert_eq(ada:expect("say").message, "Saving is delayed; the result shows once it is stored.")
ada:expect_none("say")
world.command("realm.probe", { player = "Bo", key = 7 })
assert_eq(bo:expect("say").message, "Realm probe refused: its key is taken.", "reserved by Ada's operation")
local ok, why = pcall(world.command, "realm.probe", { player = "Ada", key = 8 })
assert_eq(ok, false, "Ada is busy while the answer is held")
assert(string.find(tostring(why), "waits for its save", 1, true), tostring(why))

-- The retry stores the player and the operation's rows: the answer shows, the operation is final, the key free.
time.advance(10000)
stored(ada, "the operation stored by the retry")
world.command("realm.probe", { player = "Bo", key = 7 })
stored(bo, "the key is free again")
assert_eq(world.audit("Ada").clean, true)
assert_eq(world.audit("Bo").clean, true)
