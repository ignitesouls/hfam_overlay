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
  open; done checks are ticked and greyed out.
- **SUMMARY view:** press `0` (`[input] toggle_summary`). It also opens the
  menu straight onto the summary. It shows:
  - checks left in each region, with their names;
  - where you found each shard;
  - where you found O Mother.

How "where" works: the overlay credits each new shard (or O Mother) to the
check you finished just before it (they normally land within a second of each
other). A shard with no check finished in the last minute shows as "unknown
spot". Shards you had before the overlay started are counted but can't be
placed. The list is saved to `hfam_found.txt` next to the DLL, so restarting
the game keeps it; it starts again for a different seed.

O Mother needs to be set up once, in `[summary]`, with either:

```toml
[summary]
o_mother_flag = 0      # an event flag that turns on when O Mother is picked up
o_mother_item_id = 0   # or: a goods item ID that's in your inventory once you have it
```

Until one is set, the summary says O Mother is NOT SET UP.

To find O Mother's item ID: set `log_new_items = true` under `[summary]` and
`console = true` under `[common]`, then pick O Mother up in a test seed. The
console prints `New item: goods ID ...`; put that number in `o_mother_item_id`.
If nothing new appears (the game may turn the gesture straight into a gesture,
not an item), use `o_mother_flag` instead, with the flag from the randomizer.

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

## Torrent icon

Some seeds enable Torrent where the game normally doesn't allow it. The
`[torrent]` section of `overlay_config.toml` shows an icon in a screen corner
while the player is on one of the listed maps, or during one of the listed boss
fights:

```toml
[torrent]
icon = "torrent.png"               # PNG in the data folder
maps = ["m21", "m28_00"]           # map names, or the start of one
boss_entity_ids = [2045440800]     # the arena's boss (kept by randomizers)
boss_npc_ids = [21000010]          # the boss actually fought (NpcParam)
corner = "bottom-right"
show_map_name = false              # testing: shows the map you're on
show_boss_ids = false              # testing: shows the boss fight's IDs
```

Everything except the picture file updates while the game is running.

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