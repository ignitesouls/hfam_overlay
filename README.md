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

The overlay reads `competition_config.toml` at startup without going online, then
connects in the background. If the website doesn't answer, it keeps retrying
(after 2 s, 5 s, 10 s, 20 s, then every 30 s) and the HUD shows NOT CONNECTED
until it does; there's no need to restart the game. If the website refuses the
file itself (for example an old copy after the seed was downloaded again), it
retries once a minute. The found-list is saved under the seed ID from the file,
so shards picked up while disconnected still count once it connects.

## Shard locations (seed_data.bin)

On Dionysus seeds the shards are handed out by event scripts, so the overlay
can't work out from the regulation which checks hold them. Instead, Dionysus
writes `seed_data.bin` into the overlay folder: an encrypted list of the seed's
shard checks and its O Mother check. The overlay reads it at startup
(`src/overlay/seed_file.rs`), so the checks summary is exact from the start, and
sends the list to the website, which counts shards from it. Without the file
(older seeds), the overlay falls back to the regulation and the found-list.

The file is encrypted with AES-256-GCM so players can't simply open it and read
where the shards are. The same 32-byte key is used by Dionysus and built into the
overlay. Because the overlay has to decrypt the file, the key is inside the DLL
(split in two so it isn't stored as one readable value): this stops casual
peeking, not a determined reverse engineer.

**The key is never committed.** Both the overlay build and Dionysus read it from
the `HFAM_SEED_KEY` environment variable: 64 hex characters. To create one
(once) and save it for your Windows user, in PowerShell:

```powershell
$bytes = New-Object byte[] 32; [Security.Cryptography.RandomNumberGenerator]::Create().GetBytes($bytes)
$key = -join ($bytes | ForEach-Object { $_.ToString('x2') })
setx HFAM_SEED_KEY $key
```

Open a new terminal afterwards so the variable is set. Without it the overlay
still builds (with a warning) but can't read `seed_data.bin`, and says so in the
console. If you change the key, rebuild the overlay and regenerate every seed.

File format: `HFAMSD01` (8 bytes), a random 12-byte nonce, then the AES-256-GCM
ciphertext and 16-byte tag, with `HFAMSD01` as associated data. Decrypted, it's
UTF-8 JSON: `{"version": 1, "seed": "...", "shard_checks": [...],
"o_mother_check": ..., "package_files": {...}, "mod_files": {...},
"profile_sha256": "...", "profile_paths": [...],
"dll_files": [...]}`, where each
flag is the check's `flag_id` in `data/engus/2v2_dlc_checks.json`,
`package_files` maps every file in the seed's `package` folder (relative path)
to its SHA-256, `mod_files` does the same for its `mods` folder, and `dll_files`
lists every DLL the seed ships. `profile_sha256` is the hash of the seed's Mod
Engine profile (`dionysus.me3`) and `profile_paths` lists everything it loads,
both relative to the seed folder. Everything from `package_files` on is optional
and used by the anticheat.

## Anticheat

When a player has a personal `competition_config.toml`, the overlay runs light
cheat checks in the background (`src/overlay/integrity.rs`) and sends what it
finds with its progress uploads. Organizers see it in the website's Admin tab;
the overlay never shows it. It checks:

- the game's debug switches (no death, one shot, infinite stamina...), the same
  ones speedfog-racing watches;
- the game speed being changed while the overlay's speed key is off;
- a debugger attached to the game;
- DLLs loaded into the game from outside Windows, the game folder and the seed
  (cheat tools by name, harmless ones such as Steam, Discord, LiveSplit or an
  antivirus, or unknown), and mod loaders in the game folder;
- which mods Mod Engine 3 loaded, whichever profile it was started with
  (`src/overlay/me3_mods.rs`);
- programs that are cheat tools by name, or whose window title mentions Elden
  Ring (browsers, Discord, OBS, LiveSplit and Steam are ignored);
- every file in the seed's `package` folder against the hashes in
  `seed_data.bin`, once at startup, and the same for the `mods` folder (files may
  be missing there, because players can leave the winter look out).

Only names are sent, plus the folder of a DLL the overlay doesn't know, with the
Windows user name left out. It stops casual
cheating; anything running inside the game can be worked around.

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
- **Medal:** if the seed has author times, the medal your time earned appears
  near the top of the screen for 12 seconds, then stays small at the right end
  of the header. The website decides it and sends only the result
  (`src/overlay/medal.rs`).
- **FPS counter:** off by default. Players turn it on in Settings on the
  website; `[hud] show_fps` in `overlay_config.toml` overrules that. It steps
  aside when the status line needs the room (`src/overlay/fps.rs`).

Corner, size, logo, opacity and colours are in `[hud]` in `overlay_config.toml`.
The logo is `data/logo.png`. The panel uses Archivo Black (`assets/fonts`,
SIL Open Font License).

## French

The HUD and the checks menu are in French for players who chose French on the
website. `[common] language` in `overlay_config.toml` overrules that: `"frafr"`
or `"engus"`. A player without an overlay file gets English unless it's set.

The texts in the code stay English and go through `t("...")`
(`src/overlay/language.rs`), which looks them up in `assets/french.json`:

```json
"DEATHS": "MORTS",
"{0} LEFT": "{0} RESTANTS",
```

To fix a translation, change the right-hand side and build again. A text that
isn't in the file stays English. Don't use the joined "oe" letter: the fonts
don't have it (`cargo test` checks this).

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
HUD shows `2X SPEED` next to the status while it's on. It only works on
practice seeds, never on official or playoff ones. The website says which kind a
seed is, so no setting can change it (an offline copy, which never uploads, can
use it too). Same game setting as EldenRingTool's game speed buttons.

## The run's character

Loading an old character by accident ("Continue" on the title screen) doesn't
touch the run. The overlay remembers the characters that started on this seed in
`hfam_characters.txt`, next to the DLL (`src/overlay/run_character.rs`), and names
the loaded one in every upload. If the website answers that it isn't part of the
run, the HUD shows `WRONG CHARACTER · NOT UPLOADING` until the right one is loaded.

## Quit-out penalty

Quitting to the main menu and loading back in adds `[penalty] quit_out_seconds`
(0.5 by default, 0 = off) to your in-game time, and the HUD shows
`QUIT-OUT +0.5S` for a few seconds. Same idea as SpeedFog Racing's quit-out
penalty: a quit-out is spotted because the save's in-game time is slightly
behind the running one when it loads again. Deaths, fast travel and other
loads never trigger it, nor does loading a different save. No penalty after
you've finished.

## Torrent icon

A Torrent icon sits right above the game's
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
opacity = 1.0             # 1.0 = solid, 0.5 = half see-through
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
- [Font Awesome Free](https://fontawesome.com): the "award" and "medal" icons in `assets/medals`, [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/), recoloured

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

Set `HFAM_SEED_KEY` first (see [Shard locations](#shard-locations-seed_databin)); the script warns if it's missing.

The script runs `cargo build --locked --release --target x86_64-pc-windows-msvc`. It copies every file and directory under `dist/` into the output folder, then adds the compiled `hfam_overlay.dll`. The required packaged layout includes `overlay_config.toml`, the localized `data/` tree, and `hfam_overlay.dll`.

With `-Zip`, the script creates `hfam_overlay-<version>-windows-x86_64.zip` beside the output folder. The version comes from the workspace package metadata. The ZIP contains the packaged files at its root, without an extra output-folder wrapper.

Packaging uses a temporary staging folder and validates required files before replacing the output. An absent or empty output folder is accepted. A nonempty output folder is replaced only when its adjacent `<output>.hfam_overlay-release-owner` marker exactly identifies it as output previously created by this script. The marker is not included in the package. The script refuses output folders that are reparse points, including junctions and symbolic links, and refuses to replace nonempty unowned folders. It also refuses to publish a ZIP over a directory, reparse point, or other non-ordinary archive path, and validates a temporary ZIP before publishing it.

## Licensing

SPDX-License-Identifier: GPL-3.0-only