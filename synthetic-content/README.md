# Synthetic content

The small content set every test and scenario of the server uses (plan §13.2: the full content runs only on the
self-hosted runner). Nothing here comes from the game: the maps are drawn by hand, every number is made up except the
world settings, which are the reference server's values. The format is `docs/spec/content/format.md`.

| Map | Size | What it is for |
|---|---|---|
| 1, town | 24 × 14 | the start point (12, 6), radius 2, some of it blocked on purpose; portal 1 east to the field, portal 2 west to the corridor; linked to map 5 |
| 2, field | 32 × 20 | an open field with walls; portal 3 back to town, portal 4 to a random cell of the safe room |
| 3, corridor | 40 × 5 | walk checks: 38 cells long, 3 wide, one pillar at (20, 2); portal 5 back to town, portal 7 on the east end to (5, 2) of the corridor itself (a portal on the same map) |
| 4, safe room | 8 × 8 | the safe place (3, 3); portal 6 back to town |
| 5, twin town | 24 × 14 (the town's grid) | linked to the town (`linked`): the players of each see those of the other; no portals |
| grid 6 (no map) | 32 × 20, the field's size | used by no map, so never read: a test that draws the field (or the twin) on it carries its file in the change set (a changed client map, `docs/spec/content/reload.md` §1) |

Each arrival cell on another map is next to a portal back, never on it. `content.toml` names the format
(`format = 1`).

## Changing a map

The grid of map `n` is drawn in `drawings/<n>.txt` (`.` walkable, `#` blocked, one line per row) and stored as the
client stores grids in `grids/<n>.bin`. Edit the drawing, then write the grid again:

```sh
cargo run -p importer -- grid-from-text synthetic-content/drawings/<n>.txt synthetic-content/grids/<n>.bin
cargo run -p importer -- check synthetic-content
```

A test (`crates/content/tests/synthetic.rs`) fails when a grid is not its drawing, and when the set does not load.
