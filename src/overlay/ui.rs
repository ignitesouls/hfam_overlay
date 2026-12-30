use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, RwLock},
    time::{Duration, Instant},
};

use hudhook::ImguiRenderLoop;
use imgui::{FontConfig, FontId, FontSource};

use crate::{
    RENDERER_INITIALIZED, debug_log,
    er::speed::{try_get_game_speed, try_set_game_speed},
    overlay::{
        boss_panel::BossPanel,
        checks_menu::{ChecksMenu, MENU_FONT_SIZES, MenuData, MenuView},
        competition::CompetitionRuntime,
        config::{ConfigManager, HudConfig, RuntimeConfig},
        data::{AppState, create_state},
        embedded_font::EMBEDDED_FONT,
        found::{FoundAt, FoundTracker, Observation},
        fps::FpsCounter,
        game_monitor::is_great_rune_flag,
        hud::{
            self, HUD_FONT, HUD_FONT_SIZES, HudStatus, HudValues, SHARDS_PER_PLAYER, format_igt,
            format_shards,
        },
        icons::{LoadedIcon, load_png},
        input::InputController,
        integrity,
        language::{self, t, t_with},
        layout::normalize_swap_chain_framebuffer_scale,
        medal::{self, MedalIcons},
        quit_out::format_penalty,
        run_character::RunCharacters,
        runtime::OverlayRuntime,
        seed_file,
        style::{apply_common_config, apply_runtime_font_scale, apply_style_config},
        torrent,
    },
    util::{debug::attach_console, introspection::get_dll_directory},
};

/// The HUD's status line: the most important thing to know about the connection.
fn hud_status(
    config_error: bool,
    competition_error: bool,
    has_competition: bool,
    site_connected: Option<bool>,
    wrong_character: bool,
) -> HudStatus {
    if config_error {
        HudStatus::SettingsError
    } else if competition_error {
        HudStatus::OverlayFileProblem
    } else if !has_competition {
        // No overlay file at all: a practice seed. Nothing is wrong.
        HudStatus::Offline
    } else {
        match site_connected {
            Some(true) if wrong_character => HudStatus::WrongCharacter,
            Some(true) => HudStatus::Connected,
            Some(false) => HudStatus::NotConnected,
            None => HudStatus::Connecting,
        }
    }
}

/// Writes overlay_config.toml's error to overlay_config_error.txt next to the
/// DLL (easy to find without the console), or removes that file once the
/// settings load fine.
fn write_config_error_file(dll_directory: &std::path::Path, error: Option<&str>) {
    let path = dll_directory.join("overlay_config_error.txt");
    match error {
        Some(error) => {
            let _ = std::fs::write(
                &path,
                format!(
                    "hfam_overlay couldn't use overlay_config.toml, so it's running with default settings.\n\n{error}\n"
                ),
            );
        }
        None => {
            let _ = std::fs::remove_file(&path);
        }
    }
}

/// How long a notice (quit-out penalty, speed key refused) replaces the HUD's status line.
const NOTICE_TIME: Duration = Duration::from_secs(5);

/// "2X SPEED", "1.5X SPEED".
fn speed_tag(multiplier: f32) -> String {
    if multiplier.fract() == 0.0 {
        t_with("{0}X SPEED", multiplier as u32)
    } else {
        t_with("{0}X SPEED", format!("{multiplier:.1}"))
    }
}

/// The HUD font at each size in HUD_FONT_SIZES. ImGui's `FontId` is a pointer,
/// which Rust won't let cross threads by default; hudhook only hands the
/// overlay to its render thread, and the IDs are only ever used there, so it's
/// safe to mark them Send and Sync.
struct HudFonts(Vec<(f32, FontId)>);
unsafe impl Send for HudFonts {}
unsafe impl Sync for HudFonts {}

pub struct EROverlayUi {
    /// Whether the checks menu is open (the `[input] toggle_full_mode` key).
    full_mode: bool,
    /// The checks menu under the HUD (overlay/checks_menu.rs).
    checks_menu: ChecksMenu,
    /// Where shards and O Mother were found (overlay/found.rs).
    found: FoundTracker,
    /// How many credited shard checks were last given to the website
    /// (state.found_shard_checks), so it's only rewritten when that changes.
    reported_found_shards: usize,
    /// Whether the faster game speed is on (`[input] toggle_speed`).
    speed_on: bool,
    /// A message for the HUD's status line from here (e.g. the speed key was
    /// refused), and when it was set.
    notice: Option<(Instant, String)>,

    config: Option<Arc<RuntimeConfig>>,
    config_error: Option<String>,
    config_manager: ConfigManager,
    base_imgui_style: Option<imgui::Style>,

    input: InputController,

    state: Arc<RwLock<AppState>>,
    igt: Arc<RwLock<u32>>,
    boss_panel: BossPanel,
    runtime: OverlayRuntime,
    competition: CompetitionRuntime,
    startup_started: Instant,
    first_frame_logged: bool,
    corrected_framebuffer_scale: Option<[f32; 2]>,
    /// Why the overlay file (competition_config.toml) couldn't be used, if it couldn't.
    competition_error: Option<String>,
    /// Folder the DLL is in (the `data` folder with the pictures is inside it).
    dll_directory: PathBuf,
    /// The HUD's bold font (see overlay/hud.rs), once added to the font atlas.
    hud_fonts: Option<HudFonts>,
    /// The checks menu's list font at several sizes (see checks_menu.rs).
    menu_fonts: Option<HudFonts>,
    /// The logo to the left of the HUD, once loaded.
    hud_logo: Option<LoadedIcon>,
    /// The Torrent icon, once loaded (see overlay/torrent.rs).
    torrent_icon: Option<LoadedIcon>,
    /// The medal pictures, once loaded (see overlay/medal.rs).
    medal_icons: Option<MedalIcons>,
    /// Counts frames for the FPS counter (see overlay/fps.rs).
    fps: FpsCounter,
}

impl EROverlayUi {
    pub fn new() -> Self {
        let startup_started = Instant::now();
        let dll_directory = get_dll_directory().unwrap_or_default();
        let config_path = dll_directory.join("overlay_config.toml");
        let (config_manager, config_error) = ConfigManager::new(config_path.clone());
        let config = config_manager.current();
        let console_requested = cfg!(debug_assertions)
            || config.as_ref().is_some_and(|config| config.common.console)
            || config_error.is_some();
        let console_ready = console_requested && attach_console();

        match &config_error {
            Some(error) => debug_log!("[hfam_overlay] ❌ Configuration unavailable: {error}"),
            None => debug_log!(
                "[hfam_overlay] ✅ Loaded configuration from '{}'",
                config_path.display()
            ),
        }
        write_config_error_file(&dll_directory, config_error.as_deref());
        debug_log!(
            "[hfam_overlay] Startup diagnostics: build={}, console_requested={}, console_ready={}, dll_directory='{}'",
            if cfg!(debug_assertions) {
                "debug"
            } else {
                "release"
            },
            console_requested,
            console_ready,
            dll_directory.display()
        );

        let input = InputController::new(config.as_deref());
        let boss_panel = BossPanel::load(&dll_directory, config.as_deref());
        let checks_menu = ChecksMenu::new(boss_panel.regions());
        let (competition, competition_error) = CompetitionRuntime::load(&dll_directory);
        // The found-list belongs to one seed: the website's seed ID when there's
        // an overlay file, otherwise the checks list (offline/practice seeds).
        // The seed ID comes from the file itself, so it's the same list even
        // when the website can't be reached (shards found then aren't lost).
        let found_key = match competition.settings() {
            Some(settings) => format!("seed:{}", settings.seed_id),
            None => format!(
                "offline:{}",
                config
                    .as_ref()
                    .map_or("bosses.json", |config| config.boss.data_file.as_str())
            ),
        };
        let found = FoundTracker::load(&dll_directory, &found_key);
        if let Some(error) = &competition_error {
            debug_log!("[hfam_telemetry] Competition configuration unavailable: {error}");
        } else if competition.settings().is_some() {
            debug_log!(
                "[hfam_telemetry] Overlay file loaded; connecting to the website in the background"
            );
        }

        // This seed's shard checks from seed_data.bin, if Dionysus put one in
        // the overlay folder (overlay/seed_file.rs). Only the count is logged.
        let state = create_state();
        let seed_file = seed_file::load(&dll_directory);
        let seed_data_status = match &seed_file {
            Ok(Some(_)) => "ok",
            Ok(None) => "missing",
            Err(_) => "unreadable",
        };
        let seed_file = match seed_file {
            Ok(Some(file)) => {
                debug_log!(
                    "[seed] {}: {} shard checks",
                    seed_file::FILE_NAME,
                    file.shard_checks.len()
                );
                if let Ok(mut current) = state.write() {
                    current.shard_checks = Some(file.shard_checks.clone());
                    current.o_mother_check = file.o_mother_check;
                    current.shard_checks_from_file = true;
                }
                file
            }
            Ok(None) => seed_file::SeedFile::default(),
            Err(error) => {
                debug_log!("[seed] ⚠ {error}; using the regulation and found-list instead");
                seed_file::SeedFile::default()
            }
        };

        // Anticheat checks (overlay/integrity.rs), only for players with a
        // personal overlay file: their findings go to the organizers with
        // their progress. Nothing is shown in game.
        if competition.settings().is_some() {
            integrity::start(
                state.clone(),
                integrity::SeedInfo {
                    seed_dir: dll_directory
                        .parent()
                        .map(std::path::Path::to_path_buf)
                        .unwrap_or_else(|| dll_directory.to_path_buf()),
                    package_files: seed_file.package_files,
                    mod_files: seed_file.mod_files,
                    profile_paths: seed_file.profile_paths,
                    profile_sha256: seed_file.profile_sha256,
                    dll_files: seed_file.dll_files,
                    seed_data: seed_data_status,
                },
            );
        }
        debug_log!("[hfam_overlay] UI state constructed successfully");
        Self {
            full_mode: false,
            checks_menu,
            found,
            reported_found_shards: usize::MAX,
            speed_on: false,
            notice: None,
            config,
            config_error,
            config_manager,
            base_imgui_style: None,
            input,
            boss_panel,
            state,
            igt: Arc::new(RwLock::new(0)),
            runtime: OverlayRuntime::new(),
            competition,
            startup_started,
            first_frame_logged: false,
            corrected_framebuffer_scale: None,
            competition_error,
            dll_directory,
            hud_fonts: None,
            menu_fonts: None,
            hud_logo: None,
            torrent_icon: None,
            medal_icons: None,
            fps: FpsCounter::default(),
        }
    }

    fn hot_reload_ui_config(&mut self, imgui: &mut imgui::Context, now: Instant) {
        match self.config_manager.poll(now) {
            Ok(true) => {
                let Some(config) = self.config_manager.current() else {
                    return;
                };
                self.input.update_config(Some(config.as_ref()));
                if config.common.console {
                    attach_console();
                }

                if let Some(base_style) = self.base_imgui_style {
                    *imgui.style_mut() = base_style;
                }
                apply_style_config(imgui, config.as_ref());
                apply_runtime_font_scale(imgui, config.as_ref());
                self.config = Some(config);
                self.config_error = None;
                write_config_error_file(&self.dll_directory, None);
                debug_log!(
                    "[hfam_overlay] Hot-reloaded overlay style, layout, text, timer, and input bindings"
                );
            }
            Ok(false) => {}
            Err(error) => {
                write_config_error_file(&self.dll_directory, Some(&error));
                self.config_error = Some(error.clone());
                debug_log!(
                    "[hfam_overlay] UI config reload failed; keeping previous settings: {error}"
                );
            }
        }
    }
}

impl Default for EROverlayUi {
    fn default() -> Self {
        Self::new()
    }
}

impl ImguiRenderLoop for EROverlayUi {
    fn initialize(&mut self, imgui: &mut imgui::Context, ctx: &mut dyn hudhook::RenderContext) {
        RENDERER_INITIALIZED.store(true, std::sync::atomic::Ordering::Release);
        debug_log!(
            "[hfam_overlay] ✅ DX12 renderer initialized after {:.2?}; initializing overlay resources...",
            self.startup_started.elapsed()
        );
        self.base_imgui_style = Some(*imgui.style());

        // The main font's file, reused below for the checks menu's list font.
        let mut main_font_data: &'static [u8] = EMBEDDED_FONT;
        if let Some(config) = &self.config {
            apply_style_config(imgui, config);
            main_font_data = apply_common_config(imgui, config);
            apply_runtime_font_scale(imgui, config);

            // Pictures are loaded once, here (a new picture file needs a game restart).
            if let Some(file) = &config.hud.logo {
                self.hud_logo = load_png(&self.dll_directory, file, ctx);
            }
            if let Some(file) = &config.torrent.icon {
                self.torrent_icon = load_png(&self.dll_directory, file, ctx);
            }
        } else {
            // No usable settings: keep ImGui's own font as the main font, and
            // still show the default logo.
            imgui
                .fonts()
                .add_font(&[FontSource::DefaultFontData { config: None }]);
            if let Some(file) = &HudConfig::default().logo {
                self.hud_logo = load_png(&self.dll_directory, file, ctx);
            }
        }

        self.medal_icons = Some(MedalIcons::load(ctx));

        // The checks menu's list text: the main font at each size it may be
        // drawn at (checks_menu.rs picks the one closest to font_size scaled to
        // the screen), so it scales with the monitor and stays sharp.
        let menu_fonts = MENU_FONT_SIZES
            .iter()
            .map(|&size| {
                let id = imgui.fonts().add_font(&[FontSource::TtfData {
                    data: main_font_data,
                    size_pixels: size,
                    config: Some(FontConfig {
                        pixel_snap_h: true,
                        ..FontConfig::default()
                    }),
                }]);
                (size, id)
            })
            .collect();
        self.menu_fonts = Some(HudFonts(menu_fonts));

        // The HUD's bold font. Added after the main font, so the main font stays the default.
        // The HUD font, once per size it's drawn at (hud.rs picks the closest).
        // Drawing each size from its own copy keeps small text sharp.
        let hud_fonts = HUD_FONT_SIZES
            .iter()
            .map(|&size| {
                let id = imgui.fonts().add_font(&[FontSource::TtfData {
                    data: HUD_FONT,
                    size_pixels: size,
                    config: Some(FontConfig {
                        pixel_snap_h: true,
                        ..FontConfig::default()
                    }),
                }]);
                (size, id)
            })
            .collect();
        self.hud_fonts = Some(HudFonts(hud_fonts));

        let flag_ids = self.boss_panel.flag_ids();
        debug_log!("[hfam_overlay] Loaded {} boss flags", flag_ids.len());
        // The characters that started on this seed (overlay/run_character.rs).
        if let Ok(mut state) = self.state.write() {
            let seed_id = self
                .competition
                .settings()
                .map_or("", |settings| settings.seed_id.as_str());
            let folder = get_dll_directory().unwrap_or_default();
            state.run_characters = Some(RunCharacters::load(&folder, seed_id));
        }
        self.competition.start(self.state.clone());
        self.runtime.start(
            self.state.clone(),
            self.igt.clone(),
            flag_ids,
            self.boss_panel.item_checks(),
            self.config_manager.shared(),
            2_008_021,
            100,
            self.competition.sender(),
            self.competition.live(),
        );
        debug_log!("[hfam_overlay] Game monitor started successfully.");
    }

    fn before_render(&mut self, imgui: &mut imgui::Context, _ctx: &mut dyn hudhook::RenderContext) {
        let now = Instant::now();
        self.hot_reload_ui_config(imgui, now);
        if self.input.before_render(imgui, now) {
            debug_log!("[hfam_overlay] Simulated mouse click");
        }
    }

    fn render(&mut self, ui: &mut imgui::Ui) {
        let corrected_scale = normalize_swap_chain_framebuffer_scale(ui);
        if corrected_scale != self.corrected_framebuffer_scale {
            if let Some(reported) = corrected_scale {
                debug_log!(
                    "[hfam_overlay] Corrected framebuffer scale from {:.2}x{:.2} to 1x1; display size already uses DXGI swap-chain pixels",
                    reported[0],
                    reported[1]
                );
            }
            self.corrected_framebuffer_scale = corrected_scale;
        }

        // ---- What the player chose on the website, and the language ----
        let now = Instant::now();
        let fps = self.fps.frame(now); // counts every frame, shown or not
        let player = self
            .competition
            .live()
            .read()
            .ok()
            .and_then(|live| live.as_ref().map(|seed| seed.player.clone()))
            .unwrap_or_default();
        language::set_french(language::wants_french(
            self.config
                .as_deref()
                .map_or("", |config| config.common.language.as_str()),
            player.language.as_deref(),
        ));

        // ---- Keys: open/close the checks menu, switch list <-> summary ----
        if self.input.toggle_requested(ui) {
            self.full_mode = !self.full_mode;
            debug_log!("[hfam_overlay] Checks menu open -> {}", self.full_mode);
        }
        if self.input.summary_requested(ui) {
            if self.full_mode {
                self.checks_menu.view = match self.checks_menu.view {
                    MenuView::Checks => MenuView::Summary,
                    MenuView::Summary => MenuView::Checks,
                };
            } else {
                // The summary key also opens the menu, straight onto the summary.
                self.full_mode = true;
                self.checks_menu.view = MenuView::Summary;
            }
            debug_log!(
                "[hfam_overlay] Checks menu view -> {:?}",
                self.checks_menu.view
            );
        }

        // ---- Game speed ([input] toggle_speed, [speed]) ----
        let speed = self
            .config
            .as_deref()
            .map(|config| config.speed)
            .unwrap_or_default();
        // Practice seeds only: the website says what kind of seed this is, so no
        // setting can change it. An offline copy never uploads, so it may too.
        let speed_allowed = match self.competition.settings() {
            None => true,
            Some(_) => self
                .competition
                .live()
                .read()
                .is_ok_and(|live| live.as_ref().is_some_and(|seed| seed.is_practice)),
        };
        if self.input.speed_requested(ui) {
            if speed_allowed {
                self.speed_on = !self.speed_on;
                if !self.speed_on {
                    try_set_game_speed(1.0);
                }
                debug_log!("[speed] Faster game speed on -> {}", self.speed_on);
            } else {
                self.notice = Some((
                    Instant::now(),
                    t("SPEED KEY IS FOR PRACTICE SEEDS").to_string(),
                ));
                debug_log!("[speed] Refused: not a practice seed, or not connected yet");
            }
        }
        if self.speed_on && !speed_allowed {
            // It was on before we knew what kind of seed this is.
            self.speed_on = false;
            try_set_game_speed(1.0);
        }
        if self.speed_on
            && try_get_game_speed()
                .is_some_and(|current| (current - speed.multiplier).abs() > 0.001)
        {
            // Keep it applied (loads can reset it) and follow multiplier changes.
            try_set_game_speed(speed.multiplier);
        }
        // The anticheat (integrity.rs) ignores the game speed while this is on.
        if self
            .state
            .read()
            .is_ok_and(|state| state.overlay_speed_on != self.speed_on)
            && let Ok(mut state) = self.state.write()
        {
            state.overlay_speed_on = self.speed_on;
        }

        let io = ui.io();
        let display = [io.display_size[0], io.display_size[1]];
        let default_hud = HudConfig::default();
        let hud_config = self
            .config
            .as_deref()
            .map_or(&default_hud, |config| &config.hud);

        // ---- Where shards and O Mother were found (every frame, menu open or not) ----
        {
            let state = self.state.read().ok();
            if let Some(state) = state.as_deref() {
                let checks = state
                    .event_flags
                    .iter()
                    .filter(|(flag, _)| !is_great_rune_flag(**flag))
                    .map(|(&flag, &done)| (flag, done))
                    .collect::<HashMap<_, _>>();
                let igt_ms = self.igt.read().map(|value| u64::from(*value)).unwrap_or(0);
                self.found.observe(
                    Instant::now(),
                    &Observation {
                        flags: &checks,
                        shards: state.key_item_quantity,
                        o_mother: state.o_mother_owned,
                        igt_ms,
                    },
                );
            }
        }
        // The checks it credited with a shard go to the website too, which
        // uses them if the regulation couldn't be read (competition.rs).
        if self.found.shards().len() != self.reported_found_shards {
            let credited = self
                .found
                .shards()
                .iter()
                .filter_map(|found| match found {
                    FoundAt::Check(flag) => Some(*flag),
                    FoundAt::Unknown => None,
                })
                .collect::<Vec<_>>();
            if let Ok(mut state) = self.state.write() {
                state.found_shard_checks = credited;
                self.reported_found_shards = self.found.shards().len();
            }
        }

        // ---- The checks menu, under the HUD ----
        if self.full_mode
            && let Some(HudFonts(fonts)) = &self.hud_fonts
        {
            let state = self.state.read().ok();
            let no_flags = HashMap::new();
            let flags = state
                .as_deref()
                .map_or(&no_flags, |state| &state.event_flags);
            let done = |flag: i32| flags.get(&flag).copied().unwrap_or(false);
            // Exact when the seed's regulation was read: a done shard check is a
            // shard found there (plus any check the found-list credited that
            // the regulation reading missed). Otherwise the found-list's guesses.
            let exact_shards = state
                .as_deref()
                .and_then(|state| state.shard_checks.as_ref())
                .map(|checks| {
                    let mut found = checks
                        .iter()
                        .copied()
                        .filter(|&flag| done(flag))
                        .map(FoundAt::Check)
                        .collect::<Vec<_>>();
                    for credited in self.found.shards() {
                        if matches!(credited, FoundAt::Check(_)) && !found.contains(credited) {
                            found.push(*credited);
                        }
                    }
                    found
                });
            let o_mother_check = state.as_deref().and_then(|state| state.o_mother_check);
            let input = self.config.as_deref().map(|config| &config.input);
            // Your teammate's checks, once the website has answered (not offline, not solo).
            let teammate_checks = state.as_deref().filter(|state| {
                self.competition.settings().is_some()
                    && state.site_connected == Some(true)
                    && !state.solo_run
            });
            let data = MenuData {
                regions: self.boss_panel.regions(),
                flags,
                shards_held: state.as_deref().map_or(0, |state| state.key_item_quantity),
                found_shards: exact_shards.as_deref().unwrap_or(self.found.shards()),
                shards_exact: exact_shards.is_some(),
                o_mother_found: match o_mother_check {
                    Some(check) if done(check) => Some(FoundAt::Check(check)),
                    Some(_) => None,
                    None => self.found.o_mother(),
                },
                o_mother_set_up: o_mother_check.is_some()
                    || self
                        .config
                        .as_deref()
                        .is_some_and(|config| config.summary.o_mother_set_up()),
                list_fonts: self
                    .menu_fonts
                    .as_ref()
                    .map_or(&[][..], |HudFonts(fonts)| fonts.as_slice()),
                list_font_size: self
                    .config
                    .as_deref()
                    .map_or(20.0, |config| config.common.font_size),
                close_key: input.and_then(|input| input.toggle_full_mode.as_deref()),
                summary_key: input.and_then(|input| input.toggle_summary.as_deref()),
                config_error: self.config_error.as_deref(),
                teammate_checks: teammate_checks.map(|state| state.teammate_check_flags.as_slice()),
            };
            self.checks_menu.draw(ui, fonts, hud_config, &data);

            if !self.first_frame_logged {
                debug_log!(
                    "[hfam_overlay] ✅ First checks menu frame drawn: display={:.0}x{:.0}",
                    display[0],
                    display[1]
                );
            }
        }

        // The HUD: the scoreboard panel (see overlay/hud.rs).
        // It still shows (with default settings and "SETTINGS ERROR") if overlay_config.toml is broken.
        if let Some(HudFonts(fonts)) = &self.hud_fonts {
            let values = {
                let state = self.state.read().ok();
                let state = state.as_deref();
                let in_game_time = self.igt.read().map(|value| *value).unwrap_or(0);
                let finish = state.and_then(|state| state.player_finish_igt_ms);
                let settings = self.competition.settings();
                let site_connected = state.and_then(|state| state.site_connected);
                // This seed's checks, from the overlay's own check list ([boss] data_file).
                let (checks_done, checks_total) = state.map_or((0, 0), |state| {
                    let checks = state
                        .event_flags
                        .iter()
                        .filter(|(flag, _)| !is_great_rune_flag(**flag));
                    let (done, total) = checks
                        .fold((0usize, 0usize), |(done, total), (_, &defeated)| {
                            (done + usize::from(defeated), total + 1)
                        });
                    (done, total)
                });
                let connected = settings.is_some() && site_connected == Some(true);
                // Team numbers come from the website, so they only show once it has answered.
                let team = |value: Option<String>| {
                    value
                        .filter(|_| connected)
                        .unwrap_or_else(|| "--".to_string())
                };
                HudValues {
                    seed_name: settings
                        .map_or_else(|| "HFaM".to_string(), |settings| settings.seed_name.clone()),
                    status: hud_status(
                        self.config_error.is_some(),
                        self.competition_error.is_some(),
                        settings.is_some(),
                        site_connected,
                        // Only while a character is loaded, not on the title screen.
                        state.is_some_and(|state| {
                            state.wrong_character && state.current_block_id.is_some()
                        }),
                    ),
                    your_igt: format_igt(finish.unwrap_or(u64::from(in_game_time))),
                    finished: finish.is_some(),
                    // The website's count once connected; until then, the Kindling in your inventory.
                    your_shards: format_shards(
                        state.map_or(0, |state| {
                            if connected {
                                state.player_shard_count
                            } else {
                                state.key_item_quantity
                            }
                        }),
                        Some(SHARDS_PER_PLAYER),
                    ),
                    your_deaths: state.map_or(0, |state| state.death_count).to_string(),
                    team_shards: team(state.map(|state| {
                        format_shards(state.team_unique_shard_count, state.required_unique_shards)
                    })),
                    team_checks: team(state.map(|state| state.team_unique_check_count.to_string())),
                    team_deaths: team(
                        state
                            .and_then(|state| state.combined_death_count)
                            .map(|deaths| deaths.to_string()),
                    ),
                    offline: settings.is_none(),
                    solo: connected && state.is_some_and(|state| state.solo_run),
                    checks_done: checks_done.to_string(),
                    checks_left: checks_total.saturating_sub(checks_done).to_string(),
                    // The newest recent notice: this file's own, or a quit-out penalty.
                    notice: {
                        let penalty = state
                            .and_then(|state| state.last_quit_out_penalty)
                            .map(|(at, ms)| (at, format!("QUIT-OUT {}", format_penalty(ms))));
                        [self.notice.clone(), penalty]
                            .into_iter()
                            .flatten()
                            .filter(|(at, _)| at.elapsed() < NOTICE_TIME)
                            .max_by_key(|(at, _)| *at)
                            .map(|(_, text)| text)
                    },
                    status_tag: self.speed_on.then(|| speed_tag(speed.multiplier)),
                    fps: fps.filter(|_| hud_config.show_fps.unwrap_or(player.show_fps)),
                }
            };
            // The medal you earned: small in the HUD, and big right after the finish.
            let (earned, earned_at, finish_igt_ms) = self
                .state
                .read()
                .map(|state| {
                    (
                        state.medal,
                        state.medal_earned_at,
                        state.player_finish_igt_ms,
                    )
                })
                .unwrap_or_default();
            let icons = self.medal_icons.as_ref();
            let small_medal = earned.and_then(|earned| {
                icons
                    .and_then(|icons| icons.get(earned.medal))
                    .map(|icon| (earned.medal, icon))
            });
            hud::draw(
                ui,
                fonts,
                self.hud_logo.as_ref(),
                small_medal,
                hud_config,
                &values,
            );
            if let Some(earned) = earned
                && medal::toast_visible(earned_at, now)
            {
                medal::draw_toast(ui, fonts, icons, hud_config, earned, finish_igt_ms);
            }

            if !self.first_frame_logged {
                debug_log!(
                    "[hfam_overlay] ✅ First HUD frame drawn: display={:.0}x{:.0}",
                    display[0],
                    display[1]
                );
                self.first_frame_logged = true;
            }
        }

        // The Torrent icon (and the testing lines, if turned on) goes on top of everything.
        if let Some(config) = self.config.as_deref() {
            let (flag_on, block_id, boss_fight) = self
                .state
                .read()
                .map(|state| {
                    (
                        state.torrent_flag_on,
                        state.current_block_id,
                        state.boss_fight,
                    )
                })
                .unwrap_or_default();
            torrent::draw(
                ui,
                self.torrent_icon.as_ref(),
                &config.torrent,
                flag_on,
                block_id,
                boss_fight,
            );
        }
    }
}