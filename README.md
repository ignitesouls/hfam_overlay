# HFaM Overlay

The in-game overlay for Hallowed Flame and Might, an
[Ignite Underworld](https://underworld.ignitesouls.io) event. It is a fork of
[absoloot_overlay](https://github.com/absolootChaos/absoloot_overlay) by Shura, which is
itself a fork of [er_overlay](https://github.com/psiphicode/er_overlay) by psiphicode.
Licensed under the GNU GPL v3 (see LICENSE), like both of them.

It tracks the following data:

1. Bosses Killed
2. Total Bosses being tracked
3. Number of player deaths
4. Number of Messmer's Kindling Shards in player's inventory
  - This is compatible with Matt's Randomizer (it has custom logic that splits Kindling into shards required burn the sealing tree)
5. Number of Great Runes player has acquired

Competition manifests can independently track unique shards and unique great
runes. A seed explicitly chooses `shards`, `great_runes`, or `both` for the
compact overlay, and either category can have an optional team-wide unique
collectible requirement before the victory flag freezes the run.

---

## Victory conditions

Victory tracking is disabled by default:

```toml
[victory]
mode = "None"
```

Complete after every boss in the selected checklist:

```toml
[victory]
mode = "Checklist"
```

Complete after every supplied event flag is active:

```toml
[victory]
mode = "BossIds"
boss_ids = [10000800, 19000800]
```

Complete after one supplied event flag is active:

```toml
[victory]
mode = "OneBoss"
boss_id = 19000800
```

`BossIds` is one AND condition. Explicit IDs do not need to exist in the checklist and do not affect checklist kill or total counts. IDs must be non-negative, zero is allowed, and duplicate `BossIds` entries are normalized. Completion freezes IGT and adds `GOAL COMPLETE` above the configured overlay text. Completion remains latched until the overlay restarts.

The former `[timer].freeze_on_boss_flag` setting has been removed. Configurations that still contain it are rejected; replace it with one of the `[victory]` modes above.

## Competition telemetry

Competition telemetry is optional. A player downloads their personal
`competition_config.toml` from the Seeds tab on underworld.ignitesouls.io and places it beside
`hfam_overlay.dll`. Do not copy `competition_config.example.toml` over it: the
downloaded file contains the player's assigned seed, allowed event flags, and a
secret assignment token.

The local file does not need a teammate ID. Supabase links players through their
team and selected seed. The overlay reports configured event flags, IGT,
completed check event flags, shard inventory, and deaths. Supabase deduplicates
both checks and shard locations across the team. When a seed has an optional
unique-shard requirement, the configured win flag does not freeze a player's
IGT until the team has also reached that shard total.

Each seed option may configure unique shard flags, unique great-rune flags, or
both. The two categories are tracked independently and deduplicated across the
team. The competition scorecard only renders the collectible rows enabled for
that seed; existing shard-only seeds keep their current layout.

When competition configuration is present, compact mode uses a fixed scorecard
inspired by the Ignite Nightreign overlay. It shows the seed name followed by
player and team columns for IGT, checks, shards, and deaths. The team shard value
is the distinct union of configured shard-location flags, not the sum of both
players' inventory quantities. The team check value is likewise the distinct
union of completed check IDs, so the same location completed by both players
counts once. Reaching an optional shard requirement reveals a green team-goal
message below the compact scorecard.

The overlay can display the server-confirmed values with these template
variables in `overlay_config.toml`:

- `{player_shards}`: unique configured shard locations found by this player
- `{team_shards}`: unique configured shard locations found by either teammate
- `{player_great_runes}`: unique configured great-rune flags found by this player
- `{team_great_runes}`: unique configured great-rune flags found by either teammate
- `{teammate_igt}`: the teammate's latest IGT, or their frozen finish IGT
- `{combined_igt}`: the sum of both frozen finish IGTs

If the competition file is missing, the normal standalone overlay continues to
work. If Supabase cannot be reached, gameplay and the overlay continue; remote
values remain at their last confirmed state.

## The HUD

A panel in the top-right corner (dark and see-through, gold edges):

```
[logo]  HFAM SEED 7
        ● UNDERWORLD CONNECTED
┌ YOU ──────────────┐ ┌ TEAM ──────────┐
  IGT       1:11:30     SHARDS     5/8
  SHARDS          3     CHECKS      57
  DEATHS          4
```

- The status line says whether results are reaching the website: CONNECTED,
  CONNECTING..., NOT CONNECTED, OVERLAY FILE PROBLEM or SETTINGS ERROR.
- **Offline mode:** with no `competition_config.toml` (practice and training
  seeds), the status shows OFFLINE MODE and the right-hand card shows this
  seed's CHECKS (done / left) from the `[boss] data_file` list instead of TEAM.
- Team numbers come from the website, so they show `--` until it answers.
  Team shards are "found / required by the seed".
- Your IGT freezes and turns gold when you finish.

Corner, size, logo, opacity and colours are in `[hud]` in `overlay_config.toml`.
The logo is `data/logo.png`. The panel uses Archivo Black (`assets/fonts`,
SIL Open Font License).

## Checks menu

Press `=` (`[input] toggle_full_mode`) to open the checks menu. It opens right
under the HUD (above it if the HUD is in a bottom corner), the same width, and
never covers it. It grows to fit and scrolls if it reaches the screen edge.

- **CHECKS view:** every check in the `[boss] data_file` list (for HFaM,
  `data/engus/2v2_dlc_checks.json`), by region. Regions with checks left start
  open; done checks are ticked and greyed out. Checks only your teammate has
  done are shown in blue.
- **SUMMARY view:** press `0` (`[input] toggle_summary`). It also opens the
  menu straight onto the summary. It shows:
  - checks left in each region, with their names (with a teammate: checks
    neither of you has done);
  - checks done in each region, coloured by who did them: gold = you,
    blue = your teammate, green = both of you;
  - where you found each shard;
  - where you found O Mother.

  Your teammate's checks come back from the website with every upload, so
  they show while you're connected (not offline, and not on a solo run).

How "where" works: the randomizer only puts shards (and O Mother) on check
locations, and the seed's `regulation.bin` says what every check gives. When
you load in, the overlay reads each check's item lots from it
(`src/er/regulation.rs`, `src/overlay/seed_items.rs`):

- **Shards:** every check whose lot gives Messmer's Kindling (goods 2008021).
  A shard check that's done is a shard found there, so the summary is exact.
  These checks are also sent to the website, which counts team shards from
  them (two teammates at the same check count once). Nobody types shard flags.
- **O Mother:** the check whose lot gives a gesture. Owning O Mother = that
  check is done. `[summary] o_mother_item_id` or `o_mother_flag` override it.
- **Checks matched to a lot:** boss checks by `item_lot_id` in the checks
  list, item pickups by the flag their lot turns on. A check the console
  lists under "No item lot found for these checks" needs an `item_lot_id`
  added to the checks list; until then, the found-list covers it (a new
  shard is credited to the check finished just before it).

The found-list is saved to `hfam_found.txt` next to the DLL, so restarting the
game keeps it; it starts again for a different seed.

`log_new_items = true` (with `console = true`) prints what every check gives
when you load in, and each new item you pick up.

## Game speed

Put a key in `[input] toggle_speed` (there's none by default) to switch the
game between normal speed and `[speed] multiplier` (2.0 = twice as fast). The
HUD shows `2X SPEED` next to the status while it's on. It only works in
practice seeds (no `competition_config.toml`) unless `[speed] allow_in_races =
true`. Same game setting as EldenRingTool's game speed buttons.

## Quit-out penalty

Quitting to the main menu and loading back in adds `[penalty] quit_out_seconds`
(0.5 by default, 0 = off) to your in-game time, and the HUD shows
`QUIT-OUT +0.5S` for a few seconds. Same idea as SpeedFog Racing's quit-out
penalty: a quit-out is spotted because the save's in-game time is slightly
behind the running one when it loads again. Deaths, fast travel and other
loads never trigger it, nor does loading a different save. No penalty after
you've finished.

## Pop-up messages

Some story messages stop the game until you confirm them, like Shadow of the
Erdtree's "Somewhere, a great rune has broken…" near Shadow Keep. The overlay
turns those into blinking messages: the same text at the top of the screen,
fading by itself, so nobody loses time confirming it.

- It changes the game's event scripts in memory: every "Display Generic
  Dialog" with one button (or none) becomes a "Display Blinking Message".
  Yes/no questions are left alone.
- It looks after each loading screen, when you move to another map area, and
  once a minute. The console says what it changed, for example
  `Pop-up messages: turned 2 into blinking messages (text IDs [...])`.
- Turn it off in `overlay_config.toml`:

  ```toml
  [messages]
  popups_to_blinking=false
  ```

## Torrent icon

A Torrent icon, half see-through, sits right above the game's
summoning-monument icon on the left of the screen while you're somewhere the
seed enables Torrent. By default it shows while event flag `1056458990` is on:
the HFaM seeds turn that flag on in areas where the mod enables Torrent but
vanilla doesn't.

```toml
[torrent]
icon = "torrent.png"      # PNG in the data folder
show_when = "flag"        # or "maps" (the original way, below)
flag = 1056458990
corner = "bottom-left"
size = 64
margin = [40, 498]        # right above the summoning-monument icon (1080p pixels)
opacity = 0.5
```

The original way is kept for reference and still works with
`show_when = "maps"`: the icon then shows on the listed maps, or during the
listed boss fights:

```toml
maps = ["m21", "m28_00"]           # map names, or the start of one
boss_entity_ids = [2045440800]     # boss arenas
boss_npc_ids = [21000010]          # the boss actually being fought
```

Testing helpers: `show_map_name = true` and `show_boss_ids = true` print the
current map and boss-fight IDs next to the icon (and, with either on, whether
the flag is on).

### Credits
- [Shura](https://github.com/absolootChaos/absoloot_overlay): absoloot_overlay, the competition scorecard and telemetry this overlay is built on
- [psiphicode](https://github.com/psiphicode/er_overlay): er_overlay, the original overlay
- [Sully-](https://github.com/Sully-): for showing me hudhook, sharing code examples, and helping me with debugging the overlay
- [hudhook](https://github.com/veeenu/hudhook): a rust crate for creating in-game UI overlays, made by Andrea
- [fromsoftware-rs](https://github.com/vswarte/fromsoftware-rs): a collection of rust crates for interacting with elden ring specifically, made by Vswarte

## Building a release

Release builds require Windows, Rust with the `x86_64-pc-windows-msvc` target, and the Microsoft Visual C++ build tools used by that target. Run the script from PowerShell 5.1 or later at the repository root.

The lockfile currently resolves the `fromsoftware-rs` Git dependencies to
`16d266146bcc7e896ac0d9a2c020e0d4c07baf52`, which includes ELDEN RING
1.17.1 support. Update and validate the lockfile before claiming support for a
newer game version.

Build and package the overlay into the default `output/` folder:

```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass -File .\scripts\build-release.ps1
```

Choose a different output folder with `-OutputPath`:

```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass -File .\scripts\build-release.ps1 -OutputPath .\artifacts\hfam_overlay
```

Add `-Zip` to create a distributable archive as well:

```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass -File .\scripts\build-release.ps1 -Zip
```

The script runs `cargo build --locked --release --target x86_64-pc-windows-msvc`. It copies every file and directory under `dist/` into the output folder, then adds the compiled `hfam_overlay.dll`. The required packaged layout includes `overlay_config.toml`, the localized `data/` tree, and `hfam_overlay.dll`.

With `-Zip`, the script creates `hfam_overlay-<version>-windows-x86_64.zip` beside the output folder. The version comes from the workspace package metadata. The ZIP contains the packaged files at its root, without an extra output-folder wrapper.

Packaging uses a temporary staging folder and validates required files before replacing the output. An absent or empty output folder is accepted. A nonempty output folder is replaced only when its adjacent `<output>.hfam_overlay-release-owner` marker exactly identifies it as output previously created by this script. The marker is not included in the package. The script refuses output folders that are reparse points, including junctions and symbolic links, and refuses to replace nonempty unowned folders. It also refuses to publish a ZIP over a directory, reparse point, or other non-ordinary archive path, and validates a temporary ZIP before publishing it.

## Licensing

SPDX-License-Identifier: GPL-3.0-only