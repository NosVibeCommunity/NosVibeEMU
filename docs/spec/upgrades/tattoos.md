# Tattoos

Task 7.6 (`docs/plan/phase-7.md`, D149): learning a tattoo from its book, upgrading it, removing it, changing its
pattern. Code: `crates/systems/upgrades/src/tattoos.rs`. Data: `upgrades/tattoos.toml` (`[[tattoo]]` designs,
`[learn]`, `[[step]]`, `[change]`). A tattoo is a skill at a level 0 to 9 in one of the character's two tattoo slots
(`docs/spec/items/commands.md` §6); a change logs an item event of no item (its design's item, the tattoo before and
after, the attempt's roll) and emits `TattooChanged` (the skill window and the sheet follow).

Sources per rule: **reference** (the main reference server: the upgrade packet handler, the add, upgrade and remove
tattoo handlers, the tattoo change packet handler, the tattoo configurations), **ours**. Every action is durable
([`../economy/durability.md`](../economy/durability.md)); event sources: `upgrade tattoo learn`, `upgrade tattoo`,
`upgrade tattoo remove`, `upgrade tattoo change`.

| Rule | Source |
|---|---|
| Learn: `up_gr 81 <pocket> <slot>`, the book at that place; refused before anything is spent: no design for the book, transformed, as many tattoos as `[learn] most` (two; our text: the reference answers with a text about specialist cards), a skill of the book held already, the materials and gold | reference |
| Learning spends the gold, the materials and the book, then draws one of the book's skills; the tattoo at level 0 in the first free slot; the effect 3005, "Applied the {skill} tattoo." (chat green), `shop_end 1` | reference |
| Upgrade: `up_gr 82 1 <skill>`; protected: `up_gr 85 <mode> <skill>` with the protection scroll; the tattoo found by its skill | reference |
| The protection scroll's `u_i` opens its window: `guri 12 1 <character> 90 0` (the scroll kept) | reference (the scroll's effect value 90); council P7B U4 |
| Refused before anything is spent: no tattoo of that skill, transformed, the protection scroll not held, at +9, no step, the materials and gold | reference |
| Gold, materials and the scroll are always spent; the first `downgrade` numbers downgrade, the next `fail` fail, the rest succeed | reference (rates); ours (written order) |
| Success: +1, "Upgraded the {skill} tattoo! +{level}" (chat green and middle), the effect 3005; at +9 the server-wide shout | reference |
| Downgrade: −1 unless protected or at 0 ("Major failure! Level has been reduced by 1."; protected: "… prevented the level from dropping."; at 0 without the scroll: "Upgrade failed!", not the reference's protected line); a tattoo is never deleted; the effect 3004 | reference; reference defect (council P7B U17) |
| Fail: "Upgrade failed!"; `shop_end 2` after a protected attempt, `shop_end 1` otherwise | reference |
| Remove: `up_gr 82 2 <skill>` or `85 2 <skill>`: not transformed, the remover held (missing: the "not enough items" line, not the reference's "not enough space"); the remover spent, the slot cleared, `modal 1 Removed the {skill} tattoo.`, `shop_end 1` | reference; reference defect (its text) |
| `tchange 1 <skill> <target>`: to another skill of the same design, kept level, with the first change scroll of `[change] scrolls` held | reference (its "same cast": our design) |
| `tchange 2 <skill>`: to another skill of the design drawn at random, with `[change] random_scrolls`; a design with no other skill is refused before anything is spent (the reference removes the tattoo first, then finds nothing to draw: not copied) | reference; reference defect |
| `tchange 0 <skill> <cast>`: to a skill drawn among the designs of that cast, kept level, with the first crystal of `[change] crystals` held; refused before anything is spent when a held tattoo is of that cast or no design has it (the reference draws among every skill of the cast and refuses after the draw when it is no tattoo: ours draws only the content's tattoo skills) | reference; reference defect |
| A change: the effect 3005, "Switched to the {skill} tattoo." (chat green), `shop_end 0` | reference |
| Draws (D143): learning and a random change, the skill; an upgrade, the outcome | ours (written order) |

## Open questions

1. **What opens the tattoo window.** As the carving window ([`runes.md`](runes.md), open question 1): no window is
   recorded, the attempt checks its items.
